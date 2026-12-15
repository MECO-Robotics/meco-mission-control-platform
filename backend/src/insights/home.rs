use super::*;
use regex::Regex;
use std::{env, sync::LazyLock, time::Duration};
const CHANNELS: [(&str, &str, &str); 5] = [
    ("build", "build", "BUILD"),
    (
        "meetingPlansRecaps",
        "meeting-plans-n-recaps",
        "MEETING_PLANS_RECAPS",
    ),
    ("programming", "programming", "PROGRAMMING"),
    (
        "scoutingStrategy",
        "scouting-n-strategy",
        "SCOUTING_STRATEGY",
    ),
    (
        "transportationAttendance",
        "transportation-attendance",
        "TRANSPORTATION_ATTENDANCE",
    ),
];
fn setting(k: &str) -> Option<String> {
    env::var(k).ok().filter(|s| !s.is_empty())
}
fn strip(raw: &str) -> String {
    static TAG: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"<([^>|]+)(?:\|([^>]+))?>").unwrap());
    TAG.replace_all(raw, |m: &regex::Captures| {
        let text = m.get(2).unwrap_or_else(|| m.get(1).unwrap()).as_str();
        if m[1].starts_with('#') {
            format!("#{text}")
        } else if m[1].starts_with("!subteam^") {
            format!("@{}", text.trim_start_matches('@'))
        } else {
            text.to_owned()
        }
    })
    .replace("&amp;", "&")
    .replace("&lt;", "<")
    .replace("&gt;", ">")
    .trim()
    .to_owned()
}
fn todos(text: &str, key: &str) -> Vec<Value> {
    static LINE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:[-*•]\s+|\[[ xX]\]\s+)(.+)$").unwrap());
    text.lines().filter_map(|line|LINE.captures(line.trim())).enumerate().map(|(i,m)|{
 let s=m[1].trim();
 let (person,task)=s.split_once(": ").filter(|(a,_)|(2..=40).contains(&a.len())).map_or((None,s),|(a,t)|(Some(a),t));
 json!({"id":format!("{key}:todo-{}",i+1),"text":task,"assigneeLabel":person,"complete":m[0].to_lowercase().starts_with("[x]")})
 }).collect()
}
async fn slack(
    token: &str,
    method: &str,
    args: &[(&str, &str)],
) -> std::result::Result<Value, &'static str> {
    let body = reqwest::Client::new()
        .get(format!("https://slack.com/api/{method}"))
        .timeout(Duration::from_secs(8))
        .bearer_auth(token)
        .query(args)
        .send()
        .await
        .map_err(|_| "Slack unavailable.")?
        .json::<Value>()
        .await
        .map_err(|_| "Invalid Slack response.")?;
    if body["ok"] != true {
        return Err("Slack request failed. Check channel access and bot scopes.");
    }
    Ok(body)
}
pub(super) async fn read(Extension(actor): Extension<Identity>) -> Json<Value> {
    let channels=CHANNELS.map(|(key,name,label)|json!({"key":key,"name":name,"slackChannelId":setting(&format!("SLACK_CHANNEL_{label}_ID")),"visible":true}));
    let token = setting("SLACK_BOT_TOKEN");
    let handles = setting("SLACK_ALERT_USERGROUP_HANDLES")
        .unwrap_or_else(|| "allmentors,allstudents".into())
        .split(',')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    let mut result = json!({"slackEnabled":token.is_some(),"slackConnected":false,"slackError":null,"userEmail":actor.email.to_lowercase(),"alertUsergroupHandles":handles,"channels":channels,"unreadAlerts":[],"meetingRecap":null,"summaries":[]});
    let Some(token) = token else {
        return Json(result);
    };
    let groups = match slack(&token, "usergroups.list", &[("include_disabled", "false")]).await {
        Ok(body) => body,
        Err(e) => {
            result["slackError"] = json!(e);
            return Json(result);
        }
    };
    let mut errors = vec![];
    let mut alerts = vec![];
    let mut summaries = vec![];
    for channel in channels {
        let Some(key) = channel["slackChannelId"].as_str() else {
            continue;
        };
        let name = field(&channel, "name");
        let data = match slack(
            &token,
            "conversations.history",
            &[("channel", key), ("limit", "25")],
        )
        .await
        {
            Ok(body) => body,
            Err(e) => {
                errors.push(format!("#{name}: {e}"));
                continue;
            }
        };
        let mut source = vec![];
        let mut count = 0;
        for m in arr(&data["messages"]) {
            let ts = field(m, "ts");
            let raw = field(m, "text");
            if raw.is_empty() {
                continue;
            }
            let Some(at) = ts
                .parse::<f64>()
                .ok()
                .and_then(|s| chrono::DateTime::from_timestamp_millis((s * 1000.) as i64))
            else {
                continue;
            };
            let body = strip(raw);
            let preview = body
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(220)
                .collect::<String>();
            let author = [&m["username"], &m["bot_profile"]["name"], &m["user"]]
                .into_iter()
                .find_map(Value::as_str)
                .unwrap_or("Slack");
            let msg_id = format!("{key}:{ts}");
            let replies = m["reply_count"].as_u64().unwrap_or_default();
            let mut msg = json!({"id":msg_id,"authorName":author,"text":preview,"postedAt":at.to_rfc3339_opts(chrono::SecondsFormat::Millis,true)});
            count += 1 + replies;
            let mut brief = msg.clone();
            brief["replyCount"] = json!(replies);
            source.push(brief);
            msg["channelKey"] = channel["key"].clone();
            msg["channelName"] = json!(name);
            msg["slackMessageTs"] = json!(ts);
            let lower = raw.to_lowercase();
            let mentioned = handles
                .iter()
                .filter(|h| {
                    lower.contains(&format!("@{h}"))
                        || arr(&groups["usergroups"]).iter().any(|g| {
                            field(g, "handle").eq_ignore_ascii_case(h)
                                && raw.contains(&format!("!subteam^{}", id(g)))
                        })
                })
                .collect::<Vec<_>>();
            if !mentioned.is_empty() {
                let mut a = msg.clone();
                a["mentionedHandles"] = json!(mentioned);
                a["read"] = json!(false);
                alerts.push(a)
            }
            if channel["key"] == "meetingPlansRecaps"
                && result["meetingRecap"].is_null()
                && lower
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|s| s == "recap")
            {
                msg["todos"] = json!(todos(&body, &msg_id));
                result["meetingRecap"] = msg
            }
        }
        if !source.is_empty() && channel["key"] != "meetingPlansRecaps" {
            source.truncate(10);
            let summary = source
                .iter()
                .take(4)
                .map(|v| field(v, "text"))
                .collect::<Vec<_>>()
                .join(" ");
            summaries.push(json!({"id":format!("summary:{}",field(&channel,"key")),"channelKey":channel["key"],"channelName":name,"title":format!("Latest in #{name}"),"summary":summary,"messageCount":count,"updatedAt":source[0]["postedAt"],"sourceMessages":source}))
        }
    }
    alerts.sort_by(|a, b| field(b, "postedAt").cmp(field(a, "postedAt")));
    result["slackConnected"] = json!(errors.is_empty());
    if !errors.is_empty() {
        result["slackError"] = json!(errors.join(" | "))
    }
    result["unreadAlerts"] = json!(alerts);
    result["summaries"] = json!(summaries);
    Json(result)
}
