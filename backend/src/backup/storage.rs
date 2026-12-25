//! S3-compatible storage for copies of backups (AWS, Cloudflare R2, Backblaze B2, MinIO, ...).

use std::future::Future;
use std::path::Path;
use std::time::Duration;

use reqwest::{Client, Method, Response, Url};
use rusty_s3::actions::{
    AbortMultipartUpload, CompleteMultipartUpload, CreateMultipartUpload, DeleteObject, GetObject,
    ListObjectsV2, PutObject, UploadPart,
};
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::db::Database;
use crate::{AppResult, Error};

const SETTING: &str = "backup_storage";
/// How long a signed request is valid.
const VALID: Duration = Duration::from_secs(3600);
const MIB: u64 = 1024 * 1024;
const MIN_PART: u64 = 16 * MIB;
/// S3 allows 10,000 parts.
const MAX_PARTS: u64 = 9_000;
const ATTEMPTS: u32 = 3;

#[derive(Clone, Serialize, Deserialize)]
pub struct StorageConfig {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    /// Folder in the bucket; may be empty.
    pub prefix: String,
    pub access_key: String,
    pub secret_key: String,
}

impl StorageConfig {
    pub async fn load(db: &Database) -> AppResult<Option<Self>> {
        match db.get_setting(SETTING).await? {
            None => Ok(None),
            Some(json) => serde_json::from_str(&json)
                .map(Some)
                .map_err(|e| Error::Internal(format!("Saved backup storage: {e}"))),
        }
    }

    pub async fn save(&self, db: &Database) -> AppResult<()> {
        let json = serde_json::to_string(self).map_err(|e| Error::Internal(e.to_string()))?;
        db.set_setting(SETTING, &json).await
    }

    pub async fn clear(db: &Database) -> AppResult<()> {
        db.delete_setting(SETTING).await
    }
}

pub struct Storage {
    bucket: Bucket,
    credentials: Credentials,
    prefix: String,
    client: Client,
}

impl Storage {
    /// The configured storage, if there is one.
    pub async fn open(db: &Database) -> AppResult<Option<Self>> {
        let config = StorageConfig::load(db).await?;
        config.map(|c| Self::new(&c)).transpose()
    }

    pub fn new(config: &StorageConfig) -> AppResult<Self> {
        let invalid = |e: String| Error::InvalidInput(format!("Invalid storage settings: {e}"));
        let endpoint: Url = config.endpoint.parse().map_err(|_| {
            invalid("the endpoint must be a URL like https://s3.example.com".into())
        })?;
        if !matches!(endpoint.scheme(), "http" | "https") {
            return Err(invalid("the endpoint must start with https://".into()));
        }
        let (name, region) = (config.bucket.clone(), config.region.clone());
        let bucket = Bucket::new(endpoint, UrlStyle::Path, name, region)
            .map_err(|e| invalid(e.to_string()))?;
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(120))
            .build()
            .map_err(|e| Error::Internal(e.to_string()))?;
        Ok(Self {
            bucket,
            credentials: Credentials::new(&config.access_key, &config.secret_key),
            prefix: match config.prefix.trim_matches('/') {
                "" => String::new(),
                prefix => format!("{prefix}/"),
            },
            client,
        })
    }

    fn key(&self, path: &str) -> String {
        format!("{}{path}", self.prefix)
    }

    async fn send(&self, method: Method, url: Url, body: Vec<u8>) -> AppResult<Response> {
        let request = self.client.request(method, url).body(body);
        // The URL contains a signature, so keep it out of messages.
        let response = request.send().await.map_err(network)?;
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        Err(Error::Failed(format!(
            "The storage refused the request: {}",
            describe(&text).unwrap_or_else(|| status.to_string())
        )))
    }

    /// Check that files can be written, listed, read and deleted.
    pub async fn test(&self) -> AppResult<()> {
        let path = format!("lightpup-test-{}", uuid::Uuid::new_v4());
        self.put(&path, b"test".to_vec()).await?;
        let read = async {
            let found = self.list(&path).await?;
            let text = self.get(&path).await?.text().await.map_err(network)?;
            Ok::<_, Error>(found == [path.clone()] && text == "test")
        }
        .await;
        self.delete(&path).await?;
        match read? {
            true => Ok(()),
            false => Err(Error::Failed(
                "The storage did not return the file that was written".into(),
            )),
        }
    }

    async fn put(&self, path: &str, body: Vec<u8>) -> AppResult<()> {
        let key = self.key(path);
        let url = PutObject::new(&self.bucket, Some(&self.credentials), &key).sign(VALID);
        self.send(Method::PUT, url, body).await.map(drop)
    }

    async fn get(&self, path: &str) -> AppResult<Response> {
        let key = self.key(path);
        let url = GetObject::new(&self.bucket, Some(&self.credentials), &key).sign(VALID);
        self.send(Method::GET, url, Vec::new()).await
    }

    pub async fn delete(&self, path: &str) -> AppResult<()> {
        let key = self.key(path);
        let url = DeleteObject::new(&self.bucket, Some(&self.credentials), &key).sign(VALID);
        self.send(Method::DELETE, url, Vec::new()).await.map(drop)
    }

    /// Paths of all files that start with `start`, sorted.
    pub async fn list(&self, start: &str) -> AppResult<Vec<String>> {
        let mut paths = Vec::new();
        let mut next: Option<String> = None;
        loop {
            let mut action = ListObjectsV2::new(&self.bucket, Some(&self.credentials));
            action.with_prefix(self.key(start));
            if let Some(token) = next.take() {
                action.with_continuation_token(token);
            }
            let response = self
                .send(Method::GET, action.sign(VALID), Vec::new())
                .await?;
            let text = response.text().await.map_err(network)?;
            let page = ListObjectsV2::parse_response(&text).map_err(unexpected)?;
            for object in page.contents {
                if let Some(path) = object.key.strip_prefix(&self.prefix) {
                    paths.push(path.to_string());
                }
            }
            next = page.next_continuation_token;
            if next.is_none() {
                paths.sort();
                return Ok(paths);
            }
        }
    }

    pub async fn delete_all(&self, start: &str) -> AppResult<()> {
        for path in self.list(start).await? {
            self.delete(&path).await?;
        }
        Ok(())
    }

    pub async fn upload(&self, source: &Path, path: &str) -> AppResult<()> {
        let size = tokio::fs::metadata(source).await?.len();
        let part = part_size(size);
        let mut file = tokio::fs::File::open(source).await?;
        if size <= part {
            let mut body = Vec::new();
            file.read_to_end(&mut body).await?;
            return retry(|| self.put(path, body.clone())).await;
        }

        let key = self.key(path);
        let credentials = Some(&self.credentials);
        let url = CreateMultipartUpload::new(&self.bucket, credentials, &key).sign(VALID);
        let response = self.send(Method::POST, url, Vec::new()).await?;
        let text = response.text().await.map_err(network)?;
        let created = CreateMultipartUpload::parse_response(&text).map_err(unexpected)?;
        let id = created.upload_id();
        let result = self.upload_parts(&mut file, &key, id, part).await;
        if result.is_err() {
            // Unfinished parts would cost money forever.
            let url = AbortMultipartUpload::new(&self.bucket, credentials, &key, id).sign(VALID);
            let _ = self.send(Method::DELETE, url, Vec::new()).await;
        }
        result
    }

    async fn upload_parts(
        &self,
        file: &mut tokio::fs::File,
        key: &str,
        id: &str,
        part: u64,
    ) -> AppResult<()> {
        let credentials = Some(&self.credentials);
        let mut etags = Vec::new();
        for number in 1.. {
            let mut body = Vec::with_capacity(part as usize);
            file.take(part).read_to_end(&mut body).await?;
            if body.is_empty() {
                break;
            }
            let response = retry(|| {
                let url = UploadPart::new(&self.bucket, credentials, key, number, id).sign(VALID);
                self.send(Method::PUT, url, body.clone())
            })
            .await?;
            let etag = response.headers().get("etag").and_then(|v| v.to_str().ok());
            etags.push(etag.ok_or_else(|| unexpected("no ETag"))?.to_string());
        }
        let etags = etags.iter().map(String::as_str);
        let action = CompleteMultipartUpload::new(&self.bucket, credentials, key, id, etags);
        let url = action.sign(VALID);
        let response = self
            .send(Method::POST, url, action.body().into_bytes())
            .await?;
        // This request can fail with status 200.
        let text = response.text().await.map_err(network)?;
        match text.contains("<Error>") {
            true => Err(Error::Failed(format!(
                "The storage could not finish the upload: {}",
                describe(&text).unwrap_or_default()
            ))),
            false => Ok(()),
        }
    }

    /// Download into a new file that only its owner can read.
    pub async fn download(&self, path: &str, target: &Path) -> AppResult<()> {
        let mut response = self.get(path).await?;
        let mut file = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(target)
            .await?;
        while let Some(chunk) = response.chunk().await.map_err(network)? {
            file.write_all(&chunk).await?;
        }
        file.flush().await?;
        Ok(file.sync_all().await?)
    }
}

fn part_size(size: u64) -> u64 {
    size.div_ceil(MAX_PARTS).max(MIN_PART)
}

async fn retry<T, F: Future<Output = AppResult<T>>>(action: impl Fn() -> F) -> AppResult<T> {
    let mut attempt = 1;
    loop {
        match action().await {
            Err(_) if attempt < ATTEMPTS => {
                tokio::time::sleep(Duration::from_secs(2 * u64::from(attempt))).await;
                attempt += 1;
            }
            result => return result,
        }
    }
}

fn network(error: reqwest::Error) -> Error {
    let error = error.without_url();
    let mut text = error.to_string();
    let mut source = std::error::Error::source(&error);
    while let Some(cause) = source {
        text = format!("{text}: {cause}");
        source = cause.source();
    }
    Error::Failed(format!("Could not reach the storage: {text}"))
}

fn unexpected(error: impl std::fmt::Display) -> Error {
    Error::Failed(format!("Unexpected answer from the storage: {error}"))
}

/// Code and message of an S3 error document.
fn describe(xml: &str) -> Option<String> {
    let tag = |name: &str| {
        let (_, rest) = xml.split_once(&format!("<{name}>"))?;
        Some(rest.split_once(&format!("</{name}>"))?.0.to_string())
    };
    let code = tag("Code")?;
    Some(match tag("Message") {
        Some(message) => format!("{message} ({code})"),
        None => code,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_stay_within_the_limits_of_s3() {
        assert_eq!(part_size(1), MIN_PART);
        for size in [MIN_PART + 1, 200 * 1024 * MIB, 5 * 1024 * 1024 * MIB] {
            let part = part_size(size);
            assert!(size.div_ceil(part) <= 10_000 && part <= 5 * 1024 * MIB);
        }
    }

    #[test]
    fn errors_are_readable() {
        let xml = "<?xml?><Error><Code>NoSuchBucket</Code><Message>It is gone</Message></Error>";
        assert_eq!(describe(xml).unwrap(), "It is gone (NoSuchBucket)");
        assert_eq!(describe("<html>"), None);
    }
}
