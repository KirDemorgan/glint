use glint_shell::{Release, ShellError};

/// Talks to GitHub, so it runs only when asked: `cargo test -p glint-shell -- --ignored`.
#[test]
#[ignore = "needs the network"]
fn the_published_release_is_found_and_downloads_intact() {
    let old = "0.0.1".parse().unwrap();
    let release = Release::newer_than(old).unwrap().expect("a release");
    assert!(release.version > old);
    assert_eq!(
        Release::newer_than(release.version).unwrap(),
        None,
        "nothing is newer than the newest"
    );

    let folder = std::env::temp_dir().join(format!("glint-update-{}", std::process::id()));
    let setup = release.download(&folder).unwrap();
    assert!(std::fs::read(&setup).unwrap().starts_with(b"MZ"));
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn errors_say_what_is_wrong_with_a_release() {
    let error = "one.two".parse::<glint_shell::Version>().unwrap_err();
    assert!(matches!(error, ShellError::BadRelease(_)));
}
