use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use lettre::{AsyncTransport, Message};
use ring::{
    rand::{SecureRandom, SystemRandom},
    signature::{RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents},
};
use std::{collections::HashMap, time::Duration};

pub(super) struct Challenge {
    value: String,
    sent: i64,
    expires: i64,
    remaining: i64,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Verify {
    email: String,
    code: String,
    device_id: Option<String>,
    device_name: Option<String>,
}

pub(super) fn normalize(raw: &str) -> Result<String> {
    let email = raw.trim().to_ascii_lowercase();
    if email.len() > 254
        || email.parse::<lettre::Address>().is_err()
        || email.matches('@').count() != 1
    {
        return Err(Error::Bad("Invalid email address."));
    }
    Ok(email)
}

fn random_code(digits: u32) -> Result<String> {
    let range = 10u32.pow(digits);
    let mut bytes = [0; 4];
    loop {
        SystemRandom::new()
            .fill(&mut bytes)
            .map_err(|_| Error::Internal)?;
        let sample = u32::from_le_bytes(bytes);
        if sample < u32::MAX - u32::MAX % range {
            return Ok(format!(
                "{:0width$}",
                sample % range,
                width = digits as usize
            ));
        }
    }
}

pub(super) async fn start(
    State(auth): State<Arc<Auth>>,
    Json(body): Json<Value>,
) -> Result<Json<Value>> {
    let mailer = auth.config.mailer.as_ref().ok_or(Error::Disabled)?;
    let email = normalize(body["email"].as_str().unwrap_or(""))?;
    auth.verify_member_access(&email)?;
    let time = now();
    let code = random_code(mailer.digits)?;
    let message=Message::builder().from(mailer.from.clone()).to(email.parse().map_err(|_|Error::Bad("Invalid email address."))?)
        .subject("Mission Control sign-in code").body(format!("Your sign-in code is {code}. It expires in {} minutes. If you did not request it, ignore this message.",mailer.minutes)).map_err(|_|Error::Internal)?;
    {
        let mut challenges = auth.codes.lock().map_err(|_| Error::Internal)?;
        challenges.retain(|_, v| v.expires > time || v.sent + mailer.cooldown > time);
        if challenges
            .get(&email)
            .is_some_and(|v| v.sent + mailer.cooldown > time)
        {
            return Err(Error::Limited);
        }
        challenges.insert(
            email.clone(),
            Challenge {
                value: code.clone(),
                sent: time,
                expires: time + 60 * mailer.minutes,
                remaining: mailer.attempts,
            },
        );
    }
    if !matches!(
        tokio::time::timeout(Duration::from_secs(12), mailer.transport.send(message)).await,
        Ok(Ok(_))
    ) {
        let mut challenges = auth.codes.lock().map_err(|_| Error::Internal)?;
        if challenges
            .get(&email)
            .is_some_and(|v| v.sent == time && v.value == code)
        {
            challenges.remove(&email);
        }
        return Err(Error::Unavailable);
    }
    let (name, domain) = email.split_once('@').ok_or(Error::Internal)?;
    Ok(Json(
        json!({"sentTo":format!("{}***@{domain}",name.chars().next().unwrap_or('*')),"expiresInMinutes":mailer.minutes}),
    ))
}

pub(super) fn consume(
    codes: &mut HashMap<String, Challenge>,
    email: &str,
    code: &str,
) -> Result<()> {
    let row = codes.get_mut(email).ok_or(Error::Unauthorized)?;
    if row.remaining == 0 || row.expires <= now() {
        return Err(Error::Unauthorized);
    }
    if !bool::from(row.value.as_bytes().ct_eq(code.as_bytes())) {
        row.remaining -= 1;
        return Err(Error::Unauthorized);
    }
    codes.remove(email);
    Ok(())
}

fn verify(auth: &Auth, payload: Verify) -> Result<Identity> {
    let mailer = auth.config.mailer.as_ref().ok_or(Error::Disabled)?;
    let email = normalize(&payload.email)?;
    let code = payload.code.trim();
    if code.len() != mailer.digits as usize || !code.bytes().all(|x| x.is_ascii_digit()) {
        return Err(Error::Bad("Invalid sign-in code."));
    }
    auth.verify_member_access(&email)?;
    consume(
        &mut *auth.codes.lock().map_err(|_| Error::Internal)?,
        &email,
        code,
    )?;
    Ok(Identity::email(email, &auth.config.domain))
}

pub(super) async fn web_email(
    State(auth): State<Arc<Auth>>,
    Json(input): Json<Verify>,
) -> Result<Response> {
    let user = verify(&auth, input)?;
    sessions::create_web(auth, user).await
}

pub(super) async fn mobile_email(
    State(auth): State<Arc<Auth>>,
    Json(input): Json<Verify>,
) -> Result<Json<Value>> {
    fn field(raw: &str) -> Result<String> {
        let value = raw.trim();
        if value.is_empty() || value.chars().count() > 128 {
            return Err(Error::Bad("Invalid device identifier or name."));
        }
        Ok(value.into())
    }
    let device = sessions::Device {
        id: field(input.device_id.as_deref().unwrap_or(""))?,
        name: input.device_name.as_deref().map(field).transpose()?,
    };
    let user = verify(&auth, input)?;
    sessions::issue_mobile(auth, sessions::Login::New(user, device)).await
}

pub(super) async fn dev(
    State(auth): State<Arc<Auth>>,
    body: Option<Json<Value>>,
) -> Result<Response> {
    if !auth.config.dev_bypass {
        return Err(Error::Disabled);
    }
    let role = match body.as_ref().and_then(|b| b.get("role")) {
        None => "student",
        Some(v) if v == "student" => "student",
        Some(v) if v == "mentor" => "mentor",
        _ => return Err(Error::Bad("Invalid development role.")),
    };
    let mut user = Identity::email(
        format!("dev.{role}@{}", auth.config.domain),
        &auth.config.domain,
    );
    user.account_id = format!("local-dev-{role}");
    user.role = role.into();
    user.name = format!("Local Dev {role}");
    sessions::create_web(auth, user).await
}

#[derive(Deserialize)]
struct KeySet {
    keys: Vec<Key>,
}
#[derive(Deserialize)]
struct Key {
    kid: String,
    n: String,
    e: String,
    alg: String,
    kty: String,
}
#[derive(Deserialize)]
struct Header {
    kid: String,
    alg: String,
}
#[derive(Deserialize)]
struct Claims {
    iss: String,
    aud: String,
    sub: String,
    exp: i64,
    iat: i64,
    nbf: Option<i64>,
    email: String,
    email_verified: bool,
    hd: Option<String>,
    name: Option<String>,
    picture: Option<String>,
}

#[derive(Default)]
pub(super) struct Google(tokio::sync::Mutex<Option<(i64, KeySet)>>);

fn decode(s: &str) -> Result<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(s).map_err(|_| Error::Unauthorized)
}

impl Google {
    async fn verify(&self, token: &str) -> Result<Claims> {
        let (signed, sig) = token.rsplit_once('.').ok_or(Error::Unauthorized)?;
        let (head, claims) = signed.split_once('.').ok_or(Error::Unauthorized)?;
        let header: Header =
            serde_json::from_slice(&decode(head)?).map_err(|_| Error::Unauthorized)?;
        if header.alg != "RS256" {
            return Err(Error::Unauthorized);
        }
        let mut cache = self.0.lock().await;
        if cache.as_ref().is_none_or(|(expires, _)| *expires <= now()) {
            let response = reqwest::Client::builder()
                .timeout(Duration::from_secs(8))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|_| Error::Internal)?
                .get("https://www.googleapis.com/oauth2/v3/certs")
                .send()
                .await
                .and_then(reqwest::Response::error_for_status)
                .map_err(|_| Error::Unavailable)?;
            let ttl = response
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| {
                    v.split(',')
                        .find_map(|attr| attr.trim().strip_prefix("max-age=")?.parse::<i64>().ok())
                })
                .unwrap_or(300)
                .clamp(0, 3600);
            let keys = response
                .json::<KeySet>()
                .await
                .map_err(|_| Error::Unavailable)?;
            *cache = Some((now() + ttl, keys));
        }
        let key = cache
            .as_ref()
            .and_then(|(_, set)| {
                set.keys
                    .iter()
                    .find(|k| k.kid == header.kid && k.alg == "RS256" && k.kty == "RSA")
            })
            .ok_or(Error::Unauthorized)?;
        let rsa = RsaPublicKeyComponents {
            n: decode(&key.n)?,
            e: decode(&key.e)?,
        };
        drop(cache);
        rsa.verify(
            &RSA_PKCS1_2048_8192_SHA256,
            signed.as_bytes(),
            &decode(sig)?,
        )
        .map_err(|_| Error::Unauthorized)?;
        serde_json::from_slice(&decode(claims)?).map_err(|_| Error::Unauthorized)
    }
}

fn google_identity(config: &Config, c: Claims) -> Result<Identity> {
    let time = now();
    if !matches!(
        c.iss.as_str(),
        "accounts.google.com" | "https://accounts.google.com"
    ) || !config.clients.contains(&c.aud)
        || c.sub.trim().is_empty()
        || c.exp <= time
        || c.iat > time + 60
        || c.iat >= c.exp
        || c.nbf.is_some_and(|t| t > time)
    {
        return Err(Error::Unauthorized);
    }
    let email = normalize(&c.email)?;
    let domain = c.hd.map(|d| d.to_ascii_lowercase());
    if !c.email_verified
        || (email.ends_with(&format!("@{}", config.domain))
            && domain.as_ref() != Some(&config.domain))
    {
        return Err(Error::Forbidden(
            "Google must verify the account and hosted domain.",
        ));
    }
    let mut user = Identity::email(email, domain.as_deref().unwrap_or(&config.domain));
    user.account_id = c.sub;
    user.auth_provider = "google".into();
    user.name = c.name.unwrap_or(c.email);
    user.picture = c.picture;
    Ok(user)
}

pub(super) async fn google(
    State(auth): State<Arc<Auth>>,
    Json(body): Json<Value>,
) -> Result<Response> {
    if auth.config.clients.is_empty() {
        return Err(Error::Disabled);
    }
    let credential = body["credential"]
        .as_str()
        .ok_or(Error::Bad("Missing Google credential."))?;
    let user = google_identity(&auth.config, auth.google.verify(credential).await?)?;
    sessions::create_web(auth, user).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn email_code_is_single_use_and_locks_out_after_failed_attempts() {
        let mut records = HashMap::new();
        let challenge = || Challenge {
            value: "123456".into(),
            sent: now(),
            expires: now() + 60,
            remaining: 1,
        };
        records.insert("a".into(), challenge());
        assert!(consume(&mut records, "a", "000000").is_err());
        assert!(consume(&mut records, "a", "123456").is_err());
        records.insert("a".into(), challenge());
        consume(&mut records, "a", "123456").unwrap();
        assert!(consume(&mut records, "a", "123456").is_err());
    }

    #[test]
    fn google_identity_checks_domain_audience_verification_and_expiry() {
        let mut config = Config::base();
        config.clients = vec!["my-client".into()];
        let claims = json!({"iss":"https://accounts.google.com","sub":"account","aud":"my-client","iat":now()-5,"exp":now()+60,"email_verified":true,"hd":"mecorobotics.org","email":"user@mecorobotics.org"});
        assert!(google_identity(&config, serde_json::from_value(claims.clone()).unwrap()).is_ok());
        for (key, value) in [
            ("hd", Value::Null),
            ("email_verified", json!(false)),
            ("exp", json!(now())),
            ("aud", json!("wrong")),
            ("iss", json!("https://invalid.test")),
        ] {
            let mut invalid = claims.clone();
            invalid[key] = value;
            assert!(google_identity(&config, serde_json::from_value(invalid).unwrap()).is_err());
        }
    }
}
