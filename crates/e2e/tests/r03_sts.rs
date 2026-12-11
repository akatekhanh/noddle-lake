//! R-03 (contracts/architecture.yaml#risks): RustFS STS AssumeRole with an
//! inline session policy for one prefix reads and writes that prefix and is
//! denied on a sibling prefix; credentials live at most one hour.
//! Needs the dev stack and `dev/bootstrap.sh --write`.

use lake_e2e::clients::s3::{Client, prefix_policy};
use lake_e2e::harness::{Storage, unique};

#[tokio::test]
async fn r03_sts_prefix_session_policy_denies_sibling_prefix() {
    let st = Storage::new().unwrap();
    let bucket = &st.bucket;
    let run = unique("r03");
    let (a, b) = (format!("e2e/{run}/a"), format!("e2e/{run}/b"));
    assert!(
        st.root
            .put_object(bucket, &format!("{b}/seed"), b"sibling")
            .await
            .unwrap()
            .ok()
    );

    let tmp = st
        .sts
        .assume_role(&st.role_arn, Some(&prefix_policy(bucket, &a)), 900)
        .await
        .unwrap();
    let scoped = st.as_creds(tmp.creds);

    // Own prefix: write, read back, list.
    let put = scoped
        .put_object(bucket, &format!("{a}/x.parquet"), b"hello")
        .await
        .unwrap();
    assert!(put.ok(), "put in own prefix: {} {}", put.status, put.text());
    let get = scoped
        .get_object(bucket, &format!("{a}/x.parquet"))
        .await
        .unwrap();
    assert!(get.ok(), "get in own prefix: {} {}", get.status, get.text());
    assert_eq!(get.body, b"hello");
    let list = scoped.list_objects(bucket, &format!("{a}/")).await.unwrap();
    assert!(
        list.ok(),
        "list own prefix: {} {}",
        list.status,
        list.text()
    );
    assert_eq!(Client::keys(&list), vec![format!("{a}/x.parquet")]);

    // Sibling prefix: every operation is AccessDenied.
    for (what, r) in [
        (
            "get sibling",
            scoped
                .get_object(bucket, &format!("{b}/seed"))
                .await
                .unwrap(),
        ),
        (
            "put sibling",
            scoped
                .put_object(bucket, &format!("{b}/evil"), b"x")
                .await
                .unwrap(),
        ),
        (
            "delete sibling",
            scoped
                .delete_object(bucket, &format!("{b}/seed"))
                .await
                .unwrap(),
        ),
        (
            "list sibling",
            scoped.list_objects(bucket, &format!("{b}/")).await.unwrap(),
        ),
        (
            "list bucket root",
            scoped.list_objects(bucket, "").await.unwrap(),
        ),
    ] {
        assert_eq!(
            r.status,
            403,
            "{what}: expected 403, got {} {}",
            r.status,
            r.text()
        );
        assert!(r.text().contains("AccessDenied"), "{what}: {}", r.text());
    }
    assert_eq!(
        st.root
            .get_object(bucket, &format!("{b}/seed"))
            .await
            .unwrap()
            .body,
        b"sibling"
    );

    for k in [format!("{a}/x.parquet"), format!("{b}/seed")] {
        st.root.delete_object(bucket, &k).await.unwrap();
    }
}

#[tokio::test]
async fn r03_sts_credentials_expire_within_one_hour() {
    let st = Storage::new().unwrap();
    let before = chrono::Utc::now();
    let policy = prefix_policy(&st.bucket, "e2e/r03-expiry");
    let tmp = st
        .sts
        .assume_role(&st.role_arn, Some(&policy), 3600)
        .await
        .unwrap();
    let ttl = tmp.expiration - before;
    assert!(
        ttl <= chrono::Duration::seconds(3600 + 30),
        "TTL {ttl} exceeds one hour"
    );
    assert!(
        ttl >= chrono::Duration::seconds(3600 - 30),
        "TTL {ttl} shorter than requested"
    );

    // A tampered session token does not authorize.
    let mut forged = tmp.creds.clone();
    forged.session_token = Some("not-a-session".into());
    let r = st
        .as_creds(forged)
        .get_object(&st.bucket, "e2e/r03-expiry/x")
        .await
        .unwrap();
    assert!(
        matches!(r.status, 400 | 403),
        "tampered token accepted: {} {}",
        r.status,
        r.text()
    );
}
