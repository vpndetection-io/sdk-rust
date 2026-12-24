// The dataset transfer half: what `download` and `download_bytes` must do with
// the 302, the bytes, and a transfer that does not finish.
//
// The stub records request HEADERS, because two of the guarantees here are about
// what a request did NOT carry, and a header that was never sent is invisible to
// any assertion made on a response.

mod support;

use std::path::{Path, PathBuf};
use std::time::Duration;

use support::{Route, Stub};
use vpndetection::{DatabaseFormat, DownloadOptions, ErrorKind};

const DATASET: &str = "cdn_ip_v1";
const KEY: &str = "test-api-key-never-real";
const STORAGE_PATH: &str = "/files/cdn_ip_v1.csv.gz";

#[tokio::test]
async fn download_streams_a_dataset_to_a_path_and_leaves_no_part_file() {
    let stub = serving(Route::ok(payload())).await;
    let client = stub.client().api_key(KEY).build().expect("build");
    let scratch = Scratch::new("streamed");
    let path = scratch.join("cdn_ip_v1.csv.gz");

    let written =
        client.database().download(DATASET, DatabaseFormat::Csvgz, &path).await.expect("download");

    assert_eq!(written, payload().len() as u64);
    assert_eq!(std::fs::read(&path).expect("reading the download back"), payload().as_bytes());
    assert!(!partial_of(&path).exists(), "the .part file outlived a successful transfer");
}

/// The presigned URL authorizes itself, so the request that follows the 302 must
/// carry no credential. reqwest's redirect policy is a CLIENT-level setting and
/// some versions carry headers across a redirect, which is why the SDK issues
/// this request itself rather than trusting a policy.
#[tokio::test]
async fn the_object_storage_request_carries_no_credential() {
    let stub = serving(Route::ok(payload())).await;
    let client = stub.client().api_key(KEY).build().expect("build");
    let scratch = Scratch::new("credential");

    client
        .database()
        .download(DATASET, DatabaseFormat::Csvgz, scratch.join("cdn_ip_v1.csv.gz"))
        .await
        .expect("download");

    let requests = stub.requests();
    let api = requests
        .iter()
        .find(|call| call.path == "/api/v1/database/download")
        .expect("the download endpoint was never asked");
    assert_eq!(api.header("authorization"), Some(format!("Bearer {KEY}").as_str()));

    let storage =
        requests.iter().find(|call| call.path == STORAGE_PATH).expect("no 302 was followed");
    assert_eq!(storage.header("authorization"), None, "the key was sent to object storage");
    // Every header, plus the synthetic one holding the request target, so a key
    // smuggled into a query string is caught as well as one in a header.
    for (name, value) in &storage.headers {
        assert!(!value.contains(KEY), "the API key reached object storage in {name}");
    }
}

/// The client timeout bounds asking for the link, never the transfer, which
/// takes as long as the dataset does. Object storage here takes four times the
/// client's timeout to start answering.
#[tokio::test]
async fn the_client_timeout_does_not_bound_the_transfer() {
    let storage = Stub::start_with_delay(
        [(STORAGE_PATH.to_owned(), Route::ok(payload()))],
        Duration::from_millis(600),
    )
    .await;
    let api = Stub::start([]).await;
    let location = format!("{}{STORAGE_PATH}?X-Amz-Signature=presigned", storage.base_url);
    api.route("/api/v1/database/download", Route::json(302, "").header("Location", &location));
    let client = api
        .client()
        .api_key(KEY)
        .retries(0)
        .timeout(Duration::from_millis(150))
        .build()
        .expect("build");

    let bytes = client
        .database()
        .download_bytes(DATASET, DatabaseFormat::Csvgz)
        .await
        .expect("a slow transfer is not a stalled one");

    assert_eq!(bytes, payload().as_bytes());
}

#[tokio::test]
async fn download_bytes_agrees_with_the_streamed_copy() {
    let stub = serving(Route::ok(payload())).await;
    let client = stub.client().api_key(KEY).build().expect("build");
    let scratch = Scratch::new("agreement");
    let path = scratch.join("cdn_ip_v1.csv.gz");

    client.database().download(DATASET, DatabaseFormat::Csvgz, &path).await.expect("download");
    let bytes =
        client.database().download_bytes(DATASET, DatabaseFormat::Csvgz).await.expect("bytes");

    assert_eq!(bytes, std::fs::read(&path).expect("reading the download back"));
}

/// A short body must never be published as a whole dataset. The stub declares
/// four times the length it writes, and reqwest fails the stream against the
/// declared length before the crate's own backstop is reached; what this pins is
/// the contract, not which of the two layers enforces it.
#[tokio::test]
async fn a_truncated_transfer_fails_and_leaves_nothing_behind() {
    let short = Route::ok(payload()).promising(payload().len() as u64 * 4);
    let stub = serving(short).await;
    let client = stub.client().api_key(KEY).build().expect("build");
    let scratch = Scratch::new("truncated");
    let path = scratch.join("cdn_ip_v1.csv.gz");

    let err = client
        .database()
        .download(DATASET, DatabaseFormat::Csvgz, &path)
        .await
        .expect_err("a short body must not be written out as a whole dataset");

    assert!(err.retryable(), "a transfer that ended early is worth another attempt: {err}");
    assert!(!path.exists(), "a truncated transfer left a file that reads as a whole dataset");
    assert!(!partial_of(&path).exists(), "the .part file survived a failed transfer");
}

/// What the `.part` file is FOR. A download that dies half way must not take
/// yesterday's copy of the dataset with it, which is what writing straight to
/// the destination would do: the destination is truncated the moment the file is
/// opened, long before anyone knows whether the transfer will finish.
#[tokio::test]
async fn a_failed_transfer_leaves_the_dataset_already_on_disk_untouched() {
    let short = Route::ok(payload()).promising(payload().len() as u64 * 4);
    let stub = serving(short).await;
    let client = stub.client().api_key(KEY).build().expect("build");
    let scratch = Scratch::new("existing");
    let path = scratch.join("cdn_ip_v1.csv.gz");
    std::fs::write(&path, b"yesterday's dataset").expect("seeding the destination");

    client
        .database()
        .download(DATASET, DatabaseFormat::Csvgz, &path)
        .await
        .expect_err("the transfer must fail");

    assert_eq!(
        std::fs::read(&path).expect("yesterday's dataset is gone"),
        b"yesterday's dataset",
        "a failed download replaced a good dataset with nothing"
    );
}

#[tokio::test]
async fn a_truncated_download_bytes_fails_rather_than_returning_a_short_buffer() {
    let short = Route::ok(payload()).promising(payload().len() as u64 * 4);
    let stub = serving(short).await;
    let client = stub.client().api_key(KEY).build().expect("build");

    let err = client
        .database()
        .download_bytes(DATASET, DatabaseFormat::Csvgz)
        .await
        .expect_err("a short body must not come back as the dataset");

    assert!(err.retryable(), "a transfer that ended early is worth another attempt: {err}");
}

/// The declared length is the server's word, so it sizes nothing unchecked: a
/// `Content-Length` of 2^62 aborted the whole process in `Vec::with_capacity`
/// before a byte arrived (5.2.3). The call fails instead, naming `download`.
#[tokio::test]
async fn download_bytes_fails_a_length_no_process_can_hold() {
    let stub = serving(Route::ok("").promising(1 << 62)).await;
    let client = stub.client().api_key(KEY).build().expect("build");

    let err = client
        .database()
        .download_bytes(DATASET, DatabaseFormat::Csvgz)
        .await
        .expect_err("a 4 EiB buffer cannot be held");

    assert_eq!(err.kind(), ErrorKind::Io, "{err}");
    assert!(!err.retryable(), "{err}");
    assert!(err.message().contains("DatabaseApi::download"), "{err}");
    assert_eq!(storage_requests(&stub), 1);
}

/// A download link's query is a signature, a credential while it lasts, so a
/// failed transfer's error never carries it, in its text or in its cause:
/// through 7.1.4 a refused connection printed the whole link.
#[tokio::test]
async fn a_failed_transfer_never_prints_the_download_link() {
    let stub = Stub::start([]).await;
    let location = "http://127.0.0.1:1/files/cdn_ip_v1.csv.gz?X-Amz-Signature=secretsignature";
    stub.route("/api/v1/database/download", Route::json(302, "").header("Location", location));
    let client = stub.client().api_key(KEY).retries(0).build().expect("build");
    let scratch = Scratch::new("redacted");

    let to_file = client
        .database()
        .download(DATASET, DatabaseFormat::Csvgz, scratch.join("cdn_ip_v1.csv.gz"))
        .await
        .expect_err("nothing listens on port 1");
    let to_memory = client
        .database()
        .download_bytes(DATASET, DatabaseFormat::Csvgz)
        .await
        .expect_err("nothing listens on port 1");

    for err in [to_file, to_memory] {
        assert_eq!(err.kind(), ErrorKind::Network, "{err}");
        let mut shown = format!("{err} {err:?} {}", err.message());
        let mut cause = std::error::Error::source(&err);
        while let Some(next) = cause {
            shown.push_str(&format!(" {next} {next:?}"));
            cause = next.source();
        }
        assert!(!shown.contains("secretsignature"), "the link reached the error: {shown}");
    }
}

/// A license refusal is a client error: it carries the API's own `rc`, it is not
/// retried, and it never reaches object storage at all.
#[tokio::test]
async fn a_dataset_the_organization_does_not_license_is_refused_once() {
    let stub = Stub::start([(
        "/api/v1/database/download".to_owned(),
        Route::json(403, r#"{"rc":"NOT_LICENSED"}"#),
    )])
    .await;
    let client = stub.client().api_key(KEY).retries(3).build().expect("build");
    let scratch = Scratch::new("unlicensed");
    let path = scratch.join("hosting_ip_v1.csv.gz");

    let err = client
        .database()
        .download("hosting_ip_v1", DatabaseFormat::Csvgz, &path)
        .await
        .expect_err("an unlicensed dataset must be refused");

    assert_eq!(err.kind(), ErrorKind::Forbidden);
    assert_eq!(err.status(), Some(403));
    assert!(!err.retryable(), "a license refusal is not worth retrying");
    assert_eq!(err.message(), "NOT_LICENSED", "the API's own reason went unread");
    assert_eq!(stub.count(), 1, "a 4xx must be issued exactly once");
    assert!(!path.exists() && !partial_of(&path).exists(), "a refusal wrote something to disk");
}

#[tokio::test]
async fn each_download_asks_for_the_build_it_is_given() {
    let stub = serving(Route::ok(payload())).await;
    let client = stub.client().api_key(KEY).build().expect("build");
    let scratch = Scratch::new("build");
    let build = || DownloadOptions::new().build("20261105.0t53s5");
    let db = client.database();

    db.download_url(DATASET, DatabaseFormat::Csvgz).await.expect("live link");
    db.download_url_with(DATASET, DatabaseFormat::Csvgz, build()).await.expect("link");
    db.download_with(DATASET, DatabaseFormat::Csvgz, scratch.join("build.csv.gz"), build())
        .await
        .expect("download");
    db.download_bytes_with(DATASET, DatabaseFormat::Csvgz, build()).await.expect("bytes");

    let minted: Vec<String> = stub
        .requests()
        .iter()
        .filter(|call| call.path == "/api/v1/database/download")
        .map(|call| call.header("x-stub-target").unwrap_or_default().to_owned())
        .collect();
    let live = "/api/v1/database/download?id=cdn_ip_v1&format=csvgz";
    let pinned = format!("{live}&build=20261105.0t53s5");
    assert_eq!(minted, [live.to_owned(), pinned.clone(), pinned.clone(), pinned]);
}

/// A pruned build is gone for good, so asking again cannot help.
#[tokio::test]
async fn a_build_no_longer_kept_is_a_bad_request_with_its_410_sent_once() {
    let stub = Stub::start([(
        "/api/v1/database/download".to_owned(),
        Route::json(410, r#"{"rc":"BUILD_GONE"}"#),
    )])
    .await;
    let client = stub.client().api_key(KEY).retries(3).build().expect("build");

    let err = client
        .database()
        .download_bytes_with(
            DATASET,
            DatabaseFormat::Csvgz,
            DownloadOptions::new().build("20261029.abc123"),
        )
        .await
        .expect_err("a build no longer kept must be refused");

    assert_eq!(err.kind(), ErrorKind::BadRequest);
    assert_eq!(err.status(), Some(410));
    assert_eq!(stub.count(), 1, "a 410 must be issued exactly once");
}

/// Object storage refusing a lapsed link is a different failure from the API
/// refusing the request, and the message has to say which one happened.
#[tokio::test]
async fn a_refused_download_link_names_object_storage() {
    let stub = serving(Route::json(403, "<Error><Code>AccessDenied</Code></Error>")).await;
    let client = stub.client().api_key(KEY).retries(1).build().expect("build");

    let err = client
        .database()
        .download_bytes(DATASET, DatabaseFormat::Csvgz)
        .await
        .expect_err("a refused link must fail");

    assert_eq!(err.kind(), ErrorKind::Forbidden);
    assert!(err.message().contains("object storage"), "{}", err.message());
}

/// Only the header phase of a transfer retries. Object storage failing with a
/// 5xx before any byte has moved is asked again, and nothing has been written.
#[tokio::test]
async fn an_object_storage_5xx_before_the_first_byte_is_retried() {
    let stub = serving(Route::ok(payload())).await;
    stub.sequence(STORAGE_PATH, [Route::json(503, ""), Route::ok(payload())]);
    let client = stub.client().api_key(KEY).build().expect("build");
    let scratch = Scratch::new("storage-503");
    let path = scratch.join("cdn_ip_v1.csv.gz");

    let written = client
        .database()
        .download(DATASET, DatabaseFormat::Csvgz, &path)
        .await
        .expect("a 503 before the transfer started is worth asking again");

    assert_eq!(storage_requests(&stub), 2, "the 503 was not retried");
    assert_eq!(written, payload().len() as u64);
    assert_eq!(std::fs::read(&path).expect("reading the download back"), payload().as_bytes());
}

/// A body that dies part way is NEVER fetched again: a second copy would land
/// behind the bytes already moved. Paired with the 503 test above, so neither
/// count can pass by accident.
#[tokio::test]
async fn a_transfer_that_dies_part_way_is_never_fetched_again() {
    for method in ["download", "download_bytes"] {
        let short = Route::ok(payload()).promising(payload().len() as u64 * 4);
        let stub = serving(short).await;
        let client = stub.client().api_key(KEY).retries(3).build().expect("build");
        let scratch = Scratch::new(&format!("died-{method}"));
        let path = scratch.join("cdn_ip_v1.csv.gz");
        let database = client.database();

        let failed = match method {
            "download" => database.download(DATASET, DatabaseFormat::Csvgz, &path).await.err(),
            _ => database.download_bytes(DATASET, DatabaseFormat::Csvgz).await.err(),
        };

        assert!(failed.is_some(), "{method}: a short body must fail");
        assert_eq!(storage_requests(&stub), 1, "{method}: the dead transfer was fetched again");
    }
}

fn storage_requests(stub: &Stub) -> usize {
    stub.calls().iter().filter(|path| path.as_str() == STORAGE_PATH).count()
}

/// The API answers 302 and the whole point of `download` is the SECOND request,
/// so both must be on the record: one asking for the link, one taking the bytes.
async fn serving(storage: Route) -> std::sync::Arc<Stub> {
    let stub = Stub::start([]).await;
    let location = format!("{}{STORAGE_PATH}?X-Amz-Signature=presigned", stub.base_url);
    stub.route("/api/v1/database/download", Route::json(302, "").header("Location", &location));
    stub.route(STORAGE_PATH, storage);
    stub
}

/// A body big enough to arrive in more than one chunk, and recognizable in a
/// diff when one of these assertions fails.
fn payload() -> String {
    "ip_range_start,ip_range_end,provider\n".repeat(512)
}

fn partial_of(path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.part", path.display()))
}

/// A scratch directory that removes itself. The crate has no tempfile
/// dependency and does not need one for this: the tests write kilobytes, and a
/// directory named after the test is easier to read in a failure than a random
/// one.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("vpndetection-rust-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("creating a scratch directory");
        Self(dir)
    }

    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
