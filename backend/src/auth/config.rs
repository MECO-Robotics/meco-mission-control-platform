use super::*;
use axum::extract::ConnectInfo;
use lettre::{
    AsyncSmtpTransport, Tokio1Executor, message::Mailbox,
    transport::smtp::authentication::Credentials,
};
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    time::Duration,
};

pub(super) struct Mailer {
    pub from: Mailbox,
    pub transport: AsyncSmtpTransport<Tokio1Executor>,
    pub digits: u32,
    pub minutes: i64,
    pub cooldown: i64,
    pub attempts: i64,
}

fn get(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}
fn csv(key: &str) -> Vec<String> {
    get(key)
        .as_deref()
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}
fn number(key: &str, default: i64, max: i64) -> crate::Result<i64> {
    let Some(raw) = get(key) else {
        return Ok(default);
    };
    raw.parse()
        .ok()
        .filter(|n| (1..=max).contains(n))
        .ok_or(crate::ApiError::bad(
            "Invalid authentication configuration.",
        ))
}

impl Mailer {
    fn load(production: bool) -> crate::Result<Option<Self>> {
        let invalid = || crate::ApiError::bad("Invalid SMTP configuration.");
        let (host, user, pass) = if let Some(host) = get("AUTH_EMAIL_SMTP_HOST") {
            (
                host,
                get("AUTH_EMAIL_SMTP_USER"),
                get("AUTH_EMAIL_SMTP_PASS"),
            )
        } else if let Some(key) = get("RESEND_API_KEY") {
            ("smtp.resend.com".into(), Some("resend".into()), Some(key))
        } else {
            return Ok(None);
        };
        let from = get("AUTH_EMAIL_FROM")
            .ok_or_else(invalid)?
            .parse()
            .map_err(|_| invalid())?;
        let port = number("AUTH_EMAIL_SMTP_PORT", 587, 65535)? as u16;
        let mut builder = if !production
            && matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1")
            && user.is_none()
            && pass.is_none()
        {
            AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host)
        } else if port == 465 {
            AsyncSmtpTransport::<Tokio1Executor>::relay(&host).map_err(|_| invalid())?
        } else {
            AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&host).map_err(|_| invalid())?
        };
        match (user, pass) {
            (Some(u), Some(p)) => builder = builder.credentials(Credentials::new(u, p)),
            (None, None) => (),
            _ => return Err(invalid()),
        }
        let digits = number("AUTH_EMAIL_CODE_LENGTH", 6, 8)? as u32;
        if digits < 4 {
            return Err(invalid());
        }
        Ok(Some(Self {
            from,
            transport: builder
                .port(port)
                .timeout(Some(Duration::from_secs(12)))
                .build(),
            digits,
            minutes: number("AUTH_EMAIL_CODE_TTL_MINUTES", 10, 1440)?,
            cooldown: number("AUTH_EMAIL_CODE_RESEND_COOLDOWN_SECONDS", 60, 86400)?,
            attempts: number("AUTH_EMAIL_MAX_VERIFY_ATTEMPTS", 5, 100)?,
        }))
    }
}

pub(super) struct Config {
    pub production: bool,
    pub dev_bypass: bool,
    pub domain: String,
    pub clients: Vec<String>,
    pub origins: Vec<String>,
    pub bootstrap_admin: Option<String>,
    pub mentors: Vec<String>,
    pub subteams: HashMap<String, Vec<String>>,
    pub mailer: Option<Mailer>,
    pub local: Option<Keys>,
    proxies: Vec<IpAddr>,
    limits: [(i64, i64); 3],
}

impl Config {
    pub fn base() -> Self {
        Self {
            production: false,
            dev_bypass: false,
            domain: "mecorobotics.org".into(),
            clients: vec![],
            origins: vec![
                "http://127.0.0.1:5173".into(),
                "http://localhost:5173".into(),
            ],
            bootstrap_admin: None,
            mentors: vec![],
            subteams: HashMap::new(),
            mailer: None,
            local: None,
            proxies: vec![],
            limits: [(300, 60), (60, 60), (10, 60)],
        }
    }
    pub fn load() -> crate::Result<Self> {
        let mut cfg = Self::base();
        let dev = matches!(get("NODE_ENV").as_deref(), Some("development" | "test"));
        cfg.production = match get("NODE_ENV").as_deref() {
            Some("production") => true,
            Some("development" | "test") | None => false,
            _ => return Err(crate::ApiError::bad("Invalid NODE_ENV.")),
        };
        cfg.dev_bypass = dev && get("MC_ALLOW_DEV_BYPASS").as_deref() == Some("1");
        cfg.mailer = Mailer::load(cfg.production)?;
        cfg.clients = csv("GOOGLE_CLIENT_ID");
        if !cfg.production
            && let Some(mentor) = get("MC_MENTOR_TOKEN")
        {
            let reader = get("MC_READER_TOKEN");
            if reader.as_ref() == Some(&mentor)
                || std::iter::once(&mentor)
                    .chain(reader.iter())
                    .any(|v| v.len() < 32 || !v.bytes().all(|b| b.is_ascii_graphic()))
            {
                return Err(crate::ApiError::bad(
                    "Use distinct local tokens with at least 32 visible ASCII characters.",
                ));
            }
            cfg.local = Some(Keys { mentor, reader });
        }
        if cfg.clients.is_empty() && cfg.mailer.is_none() && cfg.local.is_none() && !cfg.dev_bypass
        {
            return Err(crate::ApiError::bad(
                "Set up Google or email authentication, or set MC_MENTOR_TOKEN for local testing.",
            ));
        }
        if let Some(s) = get("GOOGLE_ALLOWED_HOSTED_DOMAIN") {
            cfg.domain = s.trim().to_ascii_lowercase()
        }
        if let Some(email) = get("AUTH_BOOTSTRAP_ADMIN_EMAIL") {
            let email=super::providers::normalize(&email)
                .ok().filter(|email|email.rsplit_once('@').is_some_and(|(_,domain)|domain==cfg.domain))
                .ok_or(crate::ApiError::bad("AUTH_BOOTSTRAP_ADMIN_EMAIL must be an address in the configured hosted domain."))?;
            cfg.bootstrap_admin = Some(email);
        }
        cfg.mentors = csv("AUTH_MENTOR_EMAILS")
            .into_iter()
            .map(|s| s.to_ascii_lowercase())
            .collect();
        if cfg.production || get("CORS_ORIGIN").is_some() {
            cfg.origins = csv("CORS_ORIGIN");
            if cfg.origins.is_empty()
                || cfg.origins.iter().any(|o| {
                    !(o.starts_with("https://") || (!cfg.production && o.starts_with("http://")))
                })
            {
                return Err(crate::ApiError::bad(
                    "Configure explicit CORS_ORIGIN values for web sessions.",
                ));
            }
        }
        for entry in get("AUTH_MEMBER_SUBTEAMS_BY_EMAIL")
            .unwrap_or_default()
            .split(';')
        {
            if let Some((name, teams)) = entry.split_once('=') {
                cfg.subteams.insert(
                    name.trim().to_ascii_lowercase(),
                    teams
                        .split(',')
                        .map(str::trim)
                        .filter(|s| SUBTEAMS.contains(s))
                        .map(str::to_owned)
                        .collect(),
                );
            }
        }
        for ip in csv("TRUST_PROXY_IPS") {
            cfg.proxies.push(
                ip.parse()
                    .map_err(|_| crate::ApiError::bad("Invalid trusted proxy address."))?,
            )
        }
        for (policy, prefix) in cfg.limits.iter_mut().zip(["API", "AUTH", "AUTH_EMAIL"]) {
            policy.0 = number(
                &format!("{prefix}_RATE_LIMIT_MAX_REQUESTS"),
                policy.0,
                1_000_000,
            )?;
            policy.1 = number(
                &format!("{prefix}_RATE_LIMIT_WINDOW_SECONDS"),
                policy.1,
                86400,
            )?;
        }
        Ok(cfg)
    }
}

#[derive(Default)]
pub(super) struct Limits {
    windows: HashMap<(IpAddr, usize), (i64, i64)>,
    cleanup: i64,
}

impl Limits {
    pub fn allow(&mut self, cfg: &Config, req: &Request) -> Result<()> {
        let mut ip = req
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map(|v| v.0.ip())
            .unwrap_or(IpAddr::from([127, 0, 0, 1]));
        if let Some(chain) = req
            .headers()
            .get("x-forwarded-for")
            .and_then(|s| s.to_str().ok())
        {
            for addr in chain.rsplit(',') {
                if !cfg.proxies.contains(&ip) {
                    break;
                }
                ip = addr
                    .trim()
                    .parse()
                    .map_err(|_| Error::Bad("Invalid forwarded client address."))?;
            }
        }
        let path = req.uri().path();
        let scope = if path.contains("/email/") {
            2
        } else if path.starts_with("/api/auth/") {
            1
        } else {
            0
        };
        let (max, interval) = cfg.limits[scope];
        let time = now();
        if time >= self.cleanup {
            self.windows.retain(|_, w| w.0 > time);
            self.cleanup = time + 60
        }
        let window = self.windows.entry((ip, scope)).or_default();
        if window.0 <= time {
            *window = (time + interval, 0)
        }
        if window.1 >= max {
            return Err(Error::Limited);
        }
        window.1 += 1;
        Ok(())
    }
}
