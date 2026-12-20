//! Checks that the test harness itself can catch what it is meant to catch.
mod support;

use std::fs;
use support::{tree_hash, LibraryFixture};

#[test]
fn tree_hash_changes_when_any_byte_name_or_folder_changes() {
    let library = LibraryFixture::typical();
    let root = library.root();
    let kick = root.join("Vendor/808 From Mars/WAV/Kicks/Kick 01.wav");
    let original = tree_hash(root);

    let mut bytes = fs::read(&kick).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&kick, &bytes).unwrap();
    let after_edit = tree_hash(root);
    assert_ne!(after_edit, original, "a changed byte");

    fs::rename(&kick, kick.with_file_name("Kick 01b.wav")).unwrap();
    let after_rename = tree_hash(root);
    assert_ne!(after_rename, after_edit, "a renamed file");

    fs::create_dir(root.join("Vendor/Empty")).unwrap();
    assert_ne!(tree_hash(root), after_rename, "a new empty folder");
}

#[test]
fn tree_hash_is_stable_for_an_unchanged_tree() {
    let library = LibraryFixture::typical();
    assert_eq!(tree_hash(library.root()), tree_hash(library.root()));
}
