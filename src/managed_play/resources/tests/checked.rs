//! A saved listing lets an unchanged snapshot skip the full hash (#701); every change to its
//! files must still reach the hash and refuse damage.
use super::{nested_source, CHECKED, CONTENT_HASHES, FULL_VERIFICATIONS};
use crate::managed_play::resources::Resources;
use std::{fs, path::Path};

const BLOB: &str = "assets/deep/er/blob.bin";

fn sealed(root: &Path) -> Resources {
    let source = nested_source(root);
    Resources::seal(root, &source, None, |_| Ok(None)).unwrap()
}

/// Check once, returning whether it passed and how many full hashes it took.
fn check(resources: &Resources, root: &Path) -> (bool, u32) {
    FULL_VERIFICATIONS.take();
    CONTENT_HASHES.take();
    let passed = resources.verify_at(root).is_ok();
    assert_eq!(FULL_VERIFICATIONS.take(), 1);
    (passed, CONTENT_HASHES.take())
}

/// A sealed snapshot whose listing a full check has already saved.
fn checked(root: &Path) -> (Resources, std::path::PathBuf) {
    let resources = sealed(root);
    let files = resources.path_at(root);
    assert_eq!(check(&resources, root), (true, 1));
    assert!(files.parent().unwrap().join(CHECKED).is_file());
    (resources, files)
}

#[test]
fn an_unchanged_snapshot_is_hashed_once_then_trusted_by_its_listing() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let (resources, _) = checked(root);
    assert_eq!(check(&resources, root), (true, 0));
    assert_eq!(check(&resources, root), (true, 0));
}

#[test]
fn every_change_to_the_files_reaches_the_full_hash_and_damage_still_refuses() {
    type Change = fn(&Path);
    let damage: [(&str, Change); 7] = [
        ("same-size rewrite", |files| {
            fs::write(files.join(BLOB), vec![8u8; 150_000]).unwrap()
        }),
        ("truncated", |files| {
            fs::write(files.join(BLOB), vec![7u8; 10]).unwrap()
        }),
        ("added file", |files| {
            fs::write(files.join("assets/extra.bin"), b"x").unwrap()
        }),
        ("added folder", |files| {
            fs::create_dir(files.join("assets/new")).unwrap()
        }),
        ("removed file", |files| {
            fs::remove_file(files.join("assets/empty.txt")).unwrap()
        }),
        ("renamed file", |files| {
            fs::rename(files.join(BLOB), files.join("assets/deep/er/moved.bin")).unwrap()
        }),
        ("swapped for a different file of the same size", |files| {
            let swap = files.join("assets/deep/swap");
            fs::write(&swap, vec![9u8; 150_000]).unwrap();
            fs::rename(swap, files.join(BLOB)).unwrap();
        }),
    ];
    for (what, change) in damage {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let (resources, files) = checked(root);
        change(&files);
        assert_eq!(check(&resources, root), (false, 1), "{what}");
        // A refused snapshot never earns a listing: it is hashed, and refused, every time.
        assert_eq!(check(&resources, root), (false, 1), "{what}");
    }
}

#[test]
fn a_file_replaced_by_identical_bytes_is_hashed_again_and_then_trusted() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let (resources, files) = checked(root);
    let replacement = files.join("assets/deep/replacement");
    fs::copy(files.join(BLOB), &replacement).unwrap();
    fs::rename(replacement, files.join(BLOB)).unwrap();
    assert_eq!(check(&resources, root), (true, 1));
    assert_eq!(check(&resources, root), (true, 0));
}

/// A same-size write that puts the write time back still moves `ctime` on Unix.
#[cfg(unix)]
#[test]
fn a_rewrite_that_restores_the_write_time_is_still_seen_on_unix() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let (resources, files) = checked(root);
    let blob = files.join(BLOB);
    let written = fs::metadata(&blob).unwrap().modified().unwrap();
    fs::write(&blob, vec![8u8; 150_000]).unwrap();
    fs::File::options()
        .write(true)
        .open(&blob)
        .unwrap()
        .set_modified(written)
        .unwrap();
    assert_eq!(fs::metadata(&blob).unwrap().modified().unwrap(), written);
    assert_eq!(check(&resources, root), (false, 1));
}

#[test]
fn a_listing_saved_for_another_snapshot_or_unreadable_is_not_trusted() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let (resources, files) = checked(root);
    let saved = files.parent().unwrap().join(CHECKED);
    let proved: serde_json::Value = serde_json::from_slice(&fs::read(&saved).unwrap()).unwrap();
    let mut other = proved.clone();
    other["primary"] = serde_json::json!(vec![0u8; 32]);
    for (what, bytes) in [
        ("another snapshot", serde_json::to_vec(&other).unwrap()),
        ("not JSON", b"{".to_vec()),
        ("empty", Vec::new()),
    ] {
        fs::write(&saved, bytes).unwrap();
        assert_eq!(check(&resources, root), (true, 1), "{what}");
        let rewritten: serde_json::Value =
            serde_json::from_slice(&fs::read(&saved).unwrap()).unwrap();
        assert_eq!(rewritten, proved, "{what}");
    }
    fs::remove_file(&saved).unwrap();
    assert_eq!(check(&resources, root), (true, 1));
    assert_eq!(check(&resources, root), (true, 0));
}
