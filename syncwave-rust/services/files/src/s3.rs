use crate::config::S3Settings;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use hmac::{Hmac, Mac};
use reqwest::{
    header::{AUTHORIZATION, CONTENT_TYPE},
    redirect::Policy,
    Client, Method, Response,
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, time::Duration};
use syncwave_platform::SafeError;
use url::Url;

type HmacSha256 = Hmac<Sha256>;

const ALGORITHM: &str = "AWS4-HMAC-SHA256";
const SERVICE: &str = "s3";
const TERMINATOR: &str = "aws4_request";
const UNSIGNED_PAYLOAD: &str = "UNSIGNED-PAYLOAD";
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

/// S3/MinIO control-plane operations for Client-driven object uploads. Object
/// data still goes through the shared `object_store` data path; this client
/// only creates/aborts/completes multipart uploads and signs short-lived URLs
/// or POST policies. It never logs URLs, credentials or raw responses.
#[derive(Clone)]
pub struct S3Client {
    endpoint: String,
    host: String,
    region: String,
    bucket: String,
    access_key: String,
    secret_key: String,
    http: Client,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadedPart {
    pub part_number: i64,
    pub etag: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletePart {
    pub part_number: i64,
    pub etag: String,
}

#[derive(Clone, Debug)]
pub struct PresignedForm {
    pub url: String,
    pub fields: BTreeMap<String, String>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum S3Error {
    NoSuchUpload,
    Unavailable,
    Internal,
}

impl S3Client {
    pub fn new(settings: &S3Settings) -> Result<Self, SafeError> {
        let endpoint = settings.endpoint.trim_end_matches('/').to_string();
        let parsed = Url::parse(&endpoint).map_err(|_| SafeError("files_invalid_s3_endpoint"))?;
        let host = parsed[url::Position::BeforeHost..url::Position::AfterPort].to_string();
        let http = Client::builder()
            .redirect(Policy::none())
            .no_proxy()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|_| SafeError("files_s3_client_build_failed"))?;
        Ok(Self {
            endpoint,
            host,
            region: settings.region.clone(),
            bucket: settings.bucket.clone(),
            access_key: settings.access_key.clone(),
            secret_key: settings.secret_key.clone(),
            http,
        })
    }

    pub fn base_url(&self) -> String {
        format!("{}/{}", self.endpoint, self.bucket)
    }

    pub async fn initiate_multipart(&self, key: &str) -> Result<String, S3Error> {
        let response = self
            .request(
                Method::POST,
                key,
                &[("uploads".to_string(), String::new())],
                None,
            )
            .await?;
        let body = read_success(response).await?;
        let upload_id = tag_content(&body, "UploadId").ok_or(S3Error::Unavailable)?;
        let upload_id = unescape_xml(&upload_id);
        if upload_id.is_empty() {
            return Err(S3Error::Unavailable);
        }
        Ok(upload_id)
    }

    pub async fn list_parts(
        &self,
        key: &str,
        upload_id: &str,
    ) -> Result<Vec<UploadedPart>, S3Error> {
        let mut parts = Vec::new();
        let mut marker: Option<String> = None;
        for _ in 0..8 {
            let mut query = vec![("uploadId".to_string(), upload_id.to_string())];
            if let Some(marker) = &marker {
                query.push(("part-number-marker".to_string(), marker.clone()));
            }
            let response = self.request(Method::GET, key, &query, None).await?;
            let body = read_success(response).await?;
            for block in tag_blocks(&body, "Part") {
                let part_number = tag_content(&block, "PartNumber")
                    .and_then(|value| value.parse::<i64>().ok())
                    .ok_or(S3Error::Unavailable)?;
                let etag = tag_content(&block, "ETag")
                    .map(|value| unescape_xml(&value))
                    .ok_or(S3Error::Unavailable)?;
                let size = tag_content(&block, "Size")
                    .and_then(|value| value.parse::<u64>().ok())
                    .ok_or(S3Error::Unavailable)?;
                if part_number <= 0 {
                    return Err(S3Error::Unavailable);
                }
                parts.push(UploadedPart {
                    part_number,
                    etag,
                    size,
                });
            }
            let truncated = tag_content(&body, "IsTruncated")
                .is_some_and(|value| value.eq_ignore_ascii_case("true"));
            if !truncated {
                return Ok(parts);
            }
            marker = tag_content(&body, "NextPartNumberMarker").map(|value| unescape_xml(&value));
            if marker.as_deref().is_none_or(str::is_empty) {
                return Err(S3Error::Unavailable);
            }
        }
        Err(S3Error::Unavailable)
    }

    pub async fn complete_multipart(
        &self,
        key: &str,
        upload_id: &str,
        parts: &[CompletePart],
    ) -> Result<(), S3Error> {
        let mut xml = String::from("<CompleteMultipartUpload>");
        for part in parts {
            xml.push_str("<Part><PartNumber>");
            xml.push_str(&part.part_number.to_string());
            xml.push_str("</PartNumber><ETag>");
            xml.push_str(&escape_xml_text(&part.etag));
            xml.push_str("</ETag></Part>");
        }
        xml.push_str("</CompleteMultipartUpload>");
        let response = self
            .request(
                Method::POST,
                key,
                &[("uploadId".to_string(), upload_id.to_string())],
                Some(("application/xml", xml.into_bytes())),
            )
            .await?;
        let body = read_success(response).await?;
        if !body.is_empty() && !body.contains("<CompleteMultipartUploadResult") {
            return Err(S3Error::Unavailable);
        }
        Ok(())
    }

    pub async fn abort_multipart(&self, key: &str, upload_id: &str) -> Result<(), S3Error> {
        let response = self
            .request(
                Method::DELETE,
                key,
                &[("uploadId".to_string(), upload_id.to_string())],
                None,
            )
            .await?;
        read_success(response).await.map(|_| ())
    }

    pub fn presigned_get(
        &self,
        key: &str,
        now: DateTime<Utc>,
        ttl_seconds: u64,
    ) -> Result<Url, S3Error> {
        self.presign("GET", key, Vec::new(), now, ttl_seconds)
    }

    pub fn presigned_put_part(
        &self,
        key: &str,
        upload_id: &str,
        part_number: i64,
        now: DateTime<Utc>,
        ttl_seconds: u64,
    ) -> Result<Url, S3Error> {
        self.presign(
            "PUT",
            key,
            vec![
                ("partNumber".to_string(), part_number.to_string()),
                ("uploadId".to_string(), upload_id.to_string()),
            ],
            now,
            ttl_seconds,
        )
    }

    pub fn presigned_form(
        &self,
        key: &str,
        size: u64,
        now: DateTime<Utc>,
        ttl_seconds: u64,
    ) -> Result<PresignedForm, S3Error> {
        let expires_at = now + ChronoDuration::seconds(ttl_seconds as i64);
        let date = now.format("%Y%m%d").to_string();
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let scope = format!("{date}/{}/{SERVICE}/{TERMINATOR}", self.region);
        let credential = format!("{}/{}", self.access_key, scope);
        let policy = serde_json::json!({
            "expiration": expires_at.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
            "conditions": [
                ["eq", "$bucket", self.bucket],
                ["eq", "$key", key],
                ["content-length-range", size, size],
                ["eq", "$x-amz-algorithm", ALGORITHM],
                ["eq", "$x-amz-credential", credential],
                ["eq", "$x-amz-date", amz_date],
            ],
        });
        let encoded = BASE64.encode(serde_json::to_vec(&policy).map_err(|_| S3Error::Internal)?);
        let signing = signing_key(&self.secret_key, &date, &self.region);
        let signature = hex::encode(hmac_sha256(&signing, encoded.as_bytes()));
        let mut fields = BTreeMap::new();
        fields.insert("key".to_string(), key.to_string());
        fields.insert("policy".to_string(), encoded);
        fields.insert("x-amz-algorithm".to_string(), ALGORITHM.to_string());
        fields.insert("x-amz-credential".to_string(), credential);
        fields.insert("x-amz-date".to_string(), amz_date);
        fields.insert("x-amz-signature".to_string(), signature);
        Ok(PresignedForm {
            url: self.base_url(),
            fields,
            expires_at,
        })
    }

    fn presign(
        &self,
        method: &str,
        key: &str,
        extra: Vec<(String, String)>,
        now: DateTime<Utc>,
        ttl_seconds: u64,
    ) -> Result<Url, S3Error> {
        let date = now.format("%Y%m%d").to_string();
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let scope = format!("{date}/{}/{SERVICE}/{TERMINATOR}", self.region);
        let credential = format!("{}/{}", self.access_key, scope);
        let mut params = extra;
        params.push(("X-Amz-Algorithm".to_string(), ALGORITHM.to_string()));
        params.push(("X-Amz-Credential".to_string(), credential));
        params.push(("X-Amz-Date".to_string(), amz_date.clone()));
        params.push(("X-Amz-Expires".to_string(), ttl_seconds.to_string()));
        params.push(("X-Amz-SignedHeaders".to_string(), "host".to_string()));
        let canonical_query = canonical_query(&params);
        let canonical_uri = canonical_uri(&self.bucket, key);
        let canonical_request = format!(
            "{method}\n{canonical_uri}\n{canonical_query}\nhost:{}\n\nhost\n{UNSIGNED_PAYLOAD}",
            self.host
        );
        let string_to_sign = format!(
            "{ALGORITHM}\n{amz_date}\n{scope}\n{}",
            sha256_hex(canonical_request.as_bytes())
        );
        let signing = signing_key(&self.secret_key, &date, &self.region);
        let signature = hex::encode(hmac_sha256(&signing, string_to_sign.as_bytes()));
        let canonical_query = format!("{canonical_query}&X-Amz-Signature={signature}");
        self.object_url(key, &canonical_query)
    }

    fn object_url(&self, key: &str, query: &str) -> Result<Url, S3Error> {
        let mut url = format!("{}/{}", self.endpoint, self.bucket);
        url.push('/');
        url.push_str(&encode_key(key));
        if !query.is_empty() {
            url.push('?');
            url.push_str(query);
        }
        Url::parse(&url).map_err(|_| S3Error::Internal)
    }

    async fn request(
        &self,
        method: Method,
        key: &str,
        query: &[(String, String)],
        body: Option<(&str, Vec<u8>)>,
    ) -> Result<Response, S3Error> {
        let now = Utc::now();
        let date = now.format("%Y%m%d").to_string();
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let scope = format!("{date}/{}/{SERVICE}/{TERMINATOR}", self.region);
        let payload_hash = body
            .as_ref()
            .map(|(_, bytes)| sha256_hex(bytes))
            .unwrap_or_else(|| sha256_hex(&[]));
        let mut headers: Vec<(String, String)> = vec![
            ("host".to_string(), self.host.clone()),
            ("x-amz-content-sha256".to_string(), payload_hash.clone()),
            ("x-amz-date".to_string(), amz_date.clone()),
        ];
        if let Some((content_type, _)) = &body {
            headers.push(("content-type".to_string(), content_type.to_string()));
        }
        headers.sort_by(|left, right| left.0.cmp(&right.0));
        let canonical_headers = headers
            .iter()
            .map(|(name, value)| format!("{name}:{}\n", value.trim()))
            .collect::<String>();
        let signed_headers = headers
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>()
            .join(";");
        let canonical_uri = canonical_uri(&self.bucket, key);
        let canonical_query = canonical_query(query);
        let canonical_request = format!(
            "{}\n{canonical_uri}\n{canonical_query}\n{canonical_headers}\n{signed_headers}\n{payload_hash}",
            method.as_str()
        );
        let string_to_sign = format!(
            "{ALGORITHM}\n{amz_date}\n{scope}\n{}",
            sha256_hex(canonical_request.as_bytes())
        );
        let signing = signing_key(&self.secret_key, &date, &self.region);
        let signature = hex::encode(hmac_sha256(&signing, string_to_sign.as_bytes()));
        let authorization = format!(
            "{ALGORITHM} Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
            self.access_key
        );
        let url = self.object_url(key, &canonical_query)?;
        let mut request = self
            .http
            .request(method, url)
            .header(AUTHORIZATION, authorization)
            .header("x-amz-date", amz_date)
            .header("x-amz-content-sha256", payload_hash);
        if let Some((content_type, bytes)) = body {
            request = request.header(CONTENT_TYPE, content_type).body(bytes);
        }
        request.send().await.map_err(|_| S3Error::Unavailable)
    }
}

async fn read_success(response: Response) -> Result<String, S3Error> {
    let status = response.status();
    if response
        .content_length()
        .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
    {
        return Err(S3Error::Unavailable);
    }
    let bytes = response.bytes().await.map_err(|_| S3Error::Unavailable)?;
    if bytes.len() > MAX_RESPONSE_BYTES {
        return Err(S3Error::Unavailable);
    }
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let code = tag_content(&text, "Code").map(|value| unescape_xml(&value));
    if !status.is_success() || text.contains("<Error>") {
        if code.as_deref() == Some("NoSuchUpload") {
            return Err(S3Error::NoSuchUpload);
        }
        return Err(S3Error::Unavailable);
    }
    Ok(text)
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn signing_key(secret: &str, date: &str, region: &str) -> Vec<u8> {
    let date_key = hmac_sha256(format!("AWS4{secret}").as_bytes(), date.as_bytes());
    let region_key = hmac_sha256(&date_key, region.as_bytes());
    let service_key = hmac_sha256(&region_key, SERVICE.as_bytes());
    hmac_sha256(&service_key, TERMINATOR.as_bytes())
}

fn uri_encode(value: &str, encode_slash: bool) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'.' | b'~')
            || (!encode_slash && byte == b'/')
        {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

fn encode_key(key: &str) -> String {
    key.split('/')
        .map(|segment| uri_encode(segment, true))
        .collect::<Vec<_>>()
        .join("/")
}

fn canonical_uri(bucket: &str, key: &str) -> String {
    format!("/{}/{}", uri_encode(bucket, true), encode_key(key))
}

fn canonical_query(params: &[(String, String)]) -> String {
    let mut encoded: Vec<(String, String)> = params
        .iter()
        .map(|(name, value)| (uri_encode(name, true), uri_encode(value, true)))
        .collect();
    encoded.sort();
    encoded
        .into_iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("&")
}

fn tag_content(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let rest = &xml[start..];
    let end = rest.find(&close)?;
    Some(rest[..end].trim().to_string())
}

fn tag_blocks(xml: &str, tag: &str) -> Vec<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut blocks = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find(&open) {
        let after = &rest[start + open.len()..];
        let Some(end) = after.find(&close) else {
            break;
        };
        blocks.push(after[..end].to_string());
        if blocks.len() > 1024 {
            break;
        }
        rest = &after[end + close.len()..];
    }
    blocks
}

fn escape_xml_text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn unescape_xml(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(index) = rest.find('&') {
        output.push_str(&rest[..index]);
        let after = &rest[index..];
        let Some(end) = after.find(';') else {
            output.push_str(after);
            return output;
        };
        let entity = &after[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            _ if entity.starts_with('#') => {
                entity[1..].parse::<u32>().ok().and_then(char::from_u32)
            }
            _ => None,
        };
        if let Some(character) = decoded {
            output.push(character);
            rest = &after[end + 1..];
        } else {
            output.push('&');
            rest = &after[1..];
        }
    }
    output.push_str(rest);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client() -> S3Client {
        S3Client::new(&S3Settings {
            endpoint: "http://127.0.0.1:9000".to_string(),
            region: "us-east-1".to_string(),
            bucket: "syncwave-files-test".to_string(),
            access_key: "test-access".to_string(),
            secret_key: "test-secret-value".to_string(),
            force_path_style: true,
        })
        .expect("test S3 client")
    }

    #[test]
    fn sigv4_canonicalization_encodes_reserved_bytes_and_sorts_query() {
        assert_eq!(uri_encode("a b/c", true), "a%20b%2Fc");
        assert_eq!(uri_encode("a b/c", false), "a%20b/c");
        assert_eq!(encode_key("staging/123"), "staging/123");
        assert_eq!(
            canonical_query(&[
                ("uploadId".to_string(), "a+b/c".to_string()),
                ("partNumber".to_string(), "2".to_string()),
            ]),
            "partNumber=2&uploadId=a%2Bb%2Fc"
        );
        assert_eq!(
            canonical_uri("syncwave-files-test", "staging/123"),
            "/syncwave-files-test/staging/123"
        );
    }

    #[test]
    fn presigned_urls_include_only_the_bound_object_and_short_expiry() {
        let now = DateTime::parse_from_rfc3339("2026-12-18T13:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let url = client()
            .presigned_put_part("staging/123", "upload-id-1", 2, now, 30)
            .unwrap();
        let text = url.as_str();
        assert!(text.starts_with("http://127.0.0.1:9000/syncwave-files-test/staging/123?"));
        assert!(text.contains("X-Amz-Expires=30"));
        assert!(text.contains("partNumber=2"));
        assert!(text.contains("X-Amz-Signature="));
        assert!(text.contains("X-Amz-SignedHeaders=host"));
        assert!(!text.contains("test-secret-value"));
    }

    #[test]
    fn form_policy_is_bounded_and_contains_no_secret_material() {
        let now = DateTime::parse_from_rfc3339("2026-12-18T13:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let form = client()
            .presigned_form("staging/123", 4096, now, 600)
            .unwrap();
        assert_eq!(form.url, "http://127.0.0.1:9000/syncwave-files-test");
        assert_eq!(
            form.fields.get("key").map(String::as_str),
            Some("staging/123")
        );
        assert!(form.fields.contains_key("policy"));
        assert!(form.fields.contains_key("x-amz-signature"));
        assert!(!format!("{:?}", form.fields).contains("test-secret-value"));
        let policy = BASE64
            .decode(form.fields.get("policy").unwrap())
            .expect("base64 policy");
        let policy = String::from_utf8(policy).expect("policy UTF-8");
        assert!(policy.contains("\"$bucket\""));
        assert!(policy.contains("\"staging/123\""));
        assert!(policy.contains("4096,4096"));
    }

    #[test]
    fn xml_helpers_parse_object_store_and_list_parts_shapes() {
        let xml = "<ListPartsResult><IsTruncated>false</IsTruncated><Part><PartNumber>1</PartNumber><ETag>&quot;abc&quot;</ETag><Size>42</Size></Part><Part><PartNumber>2</PartNumber><ETag>def</ETag><Size>9</Size></Part></ListPartsResult>";
        assert_eq!(tag_content(xml, "IsTruncated").as_deref(), Some("false"));
        let blocks = tag_blocks(xml, "Part");
        assert_eq!(blocks.len(), 2);
        assert_eq!(
            tag_content(&blocks[0], "ETag").map(|value| unescape_xml(&value)),
            Some("\"abc\"".to_string())
        );
        assert_eq!(tag_content(&blocks[1], "PartNumber").as_deref(), Some("2"));
        assert_eq!(escape_xml_text("a<b&c"), "a&lt;b&amp;c");
        assert_eq!(unescape_xml("&#34;abc&#34;"), "\"abc\"");
        assert_eq!(unescape_xml("&amp;&#x26;"), "&&");
    }
}
