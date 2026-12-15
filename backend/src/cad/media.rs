use super::*;
use ring::hmac;
use url::Url;

fn segment(name: &str, fallback: &str) -> String {
    let cleaned = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase();
    if cleaned.is_empty() {
        fallback.into()
    } else {
        cleaned.chars().take(80).collect()
    }
}

fn mac(key: &[u8], value: &str) -> Vec<u8> {
    hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), value.as_bytes())
        .as_ref()
        .to_vec()
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

struct Storage {
    endpoint: Url,
    access: String,
    secret: String,
    bucket: String,
    region: String,
    ttl: usize,
}
impl Storage {
    fn load(team: &str) -> Option<Self> {
        let endpoint = Url::parse(&setting("S3_ENDPOINT")?).ok()?;
        if endpoint.host().is_none()
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
        {
            return None;
        }
        if endpoint.scheme() != "https"
            && !(endpoint.scheme() == "http"
                && setting("NODE_ENV").as_deref() != Some("production")
                && matches!(endpoint.host_str(), Some("localhost" | "127.0.0.1")))
        {
            return None;
        }
        let bucket = if let Some(prefix) = setting("S3_BUCKET_PREFIX") {
            let prefix = segment(&prefix, "media")
                .chars()
                .take(40)
                .collect::<String>();
            let prefix = prefix.trim_end_matches('-');
            let suffix = segment(team, "default-team")
                .chars()
                .take(62 - prefix.len())
                .collect::<String>();
            format!("{prefix}-{}", suffix.trim_end_matches('-'))
        } else {
            setting("S3_BUCKET")?
        };
        if !bucket
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
            || bucket.contains("..")
        {
            return None;
        }
        Some(Self {
            endpoint,
            access: setting("S3_ACCESS_KEY_ID")?,
            secret: setting("S3_SECRET_ACCESS_KEY")?,
            bucket,
            region: setting("S3_REGION")?,
            ttl: limit("S3_PRESIGN_TTL_SECONDS", 300, 3600),
        })
    }
    fn sign(&self, key: &str, size: u64, mime: &str, timestamp: &str) -> String {
        let day = &timestamp[..8];
        let scope = format!("{day}/{}/s3/aws4_request", self.region);
        let host = &self.endpoint[url::Position::BeforeHost..url::Position::AfterPort];
        let path = format!(
            "{}/{}/{key}",
            self.endpoint.path().trim_end_matches('/'),
            self.bucket
        );
        let headers = "content-length;content-type;host";
        let query = format!(
            "X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential={}&X-Amz-Date={timestamp}&X-Amz-Expires={}&X-Amz-SignedHeaders={}",
            encode(&format!("{}/{scope}", self.access)),
            self.ttl,
            encode(headers)
        );
        let canonical = format!(
            "PUT\n{path}\n{query}\ncontent-length:{size}\ncontent-type:{mime}\nhost:{host}\n\n{headers}\nUNSIGNED-PAYLOAD"
        );
        let signing = format!(
            "AWS4-HMAC-SHA256\n{timestamp}\n{scope}\n{}",
            sha(canonical.as_bytes())
        );
        let derived = scope
            .split('/')
            .fold(format!("AWS4{}", self.secret).into_bytes(), |key, part| {
                mac(&key, part)
            });
        format!(
            "{}://{host}{path}?{query}&X-Amz-Signature={}",
            self.endpoint.scheme(),
            hex(&mac(&derived, &signing))
        )
    }
}

pub(super) async fn presign(
    State(store): State<Arc<Store>>,
    Extension(user): Extension<Identity>,
    uri: Uri,
    Json(input): Json<Value>,
) -> Result<Response> {
    require_external(&store)?;
    let (kind, max) = if uri.path().ends_with("video-upload") {
        (
            "video",
            limit("MEDIA_VIDEO_UPLOAD_MAX_BYTES", 250 << 20, 500 << 20),
        )
    } else {
        (
            "image",
            limit("MEDIA_IMAGE_UPLOAD_MAX_BYTES", 15 << 20, 50 << 20),
        )
    };
    let project = required(&input, "projectId")?;
    let file = required(&input, "fileName")?;
    let mime = required(&input, "contentType")?.to_ascii_lowercase();
    if !mime.starts_with(&format!("{kind}/"))
        || file.len() > 200
        || mime.len() > 100
        || !mime
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"./+-".contains(&c))
    {
        return Err(ApiError::bad("Invalid file name or media type."));
    }
    let size = input["sizeBytes"]
        .as_u64()
        .filter(|s| *s > 0)
        .ok_or(ApiError::bad("Invalid upload size."))?;
    if size > max as u64 {
        return Ok((
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({"message":"Upload size exceeded."})),
        )
            .into_response());
    }
    let ws = store.read()?;
    let team = text(&find(&ws.data["projects"], project)?["teamId"]);
    let Some(s3) = Storage::load(team) else {
        return Ok((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"message":"Media storage is not configured."})),
        )
            .into_response());
    };
    let date = Utc::now();
    let stem = file.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(file);
    let ext = match mime.as_str() {
        "image/jpeg" | "image/jpg" => "jpg",
        "image/svg+xml" => "svg",
        "video/quicktime" => "mov",
        "video/x-m4v" => "m4v",
        _ => mime.split('/').nth(1).unwrap_or("bin"),
    };
    let key = format!(
        "projects/{}/{kind}s/{}/{}-{}-{}.{}",
        segment(project, "project"),
        date.format("%Y/%m"),
        date.timestamp_millis(),
        id(),
        segment(stem, kind),
        segment(ext, "bin")
    );
    let url = s3.sign(
        &key,
        size,
        &mime,
        &date.format("%Y%m%dT%H%M%SZ").to_string(),
    );
    let public = setting("S3_PUBLIC_BASE_URL").unwrap_or_else(|| s3.endpoint.to_string());
    let result = json!({"expiresInSeconds":s3.ttl,"headers":{"Content-Type":mime},"key":key,"method":"PUT","publicUrl":format!("{}/{}/{key}",public.trim_end_matches('/'),s3.bucket),"uploadUrl":url});
    let principal = format!("{team}:{}", user.account_id);
    let quota = limit("MEDIA_UPLOAD_QUOTA_BYTES_PER_HOUR", 1 << 30, 10usize << 30) as u64;
    let reserved = blocking(move || {
        store.mutate(|data| {
            let records = rows(data, "mediaQuota");
            let now = date.timestamp();
            records.retain(|r| r["start"].as_i64().is_some_and(|t| t > now - 3600));
            if let Some(entry) = records.iter_mut().find(|r| r["id"] == principal) {
                let total = entry["bytes"].as_u64().unwrap_or(0).saturating_add(size);
                if total > quota {
                    return Ok(json!(false));
                }
                entry["bytes"] = json!(total);
            } else if size <= quota {
                records.push(json!({"id":principal,"start":now,"bytes":size}))
            } else {
                return Ok(json!(false));
            }
            Ok(json!(true))
        })
    })
    .await?;
    if reserved == false {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({"message":"Hourly media quota exceeded."})),
        )
            .into_response());
    }
    Ok(Json(result).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_put_binds_length_and_type_and_preserves_endpoint_prefix() {
        let store = Storage {
            endpoint: Url::parse("https://store.example.test:9443/media").unwrap(),
            access: "client".into(),
            secret: "test-only".into(),
            bucket: "bucket".into(),
            region: "us-east-1".into(),
            ttl: 300,
        };
        let sign =
            |size, mime| store.sign("projects/demo/image.jpg", size, mime, "20261215T121314Z");
        let first = sign(42, "image/jpeg");
        assert!(
            first.starts_with(
                "https://store.example.test:9443/media/bucket/projects/demo/image.jpg?"
            )
        );
        assert!(first.contains("X-Amz-SignedHeaders=content-length%3Bcontent-type%3Bhost"));
        assert!(!first.contains("test-only"));
        assert_ne!(first, sign(43, "image/jpeg"));
        assert_ne!(first, sign(42, "image/png"));
    }
}
