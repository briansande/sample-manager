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

#[test]
#[should_panic(expected = "differs only by case")]
fn fixture_refuses_a_file_that_clashes_with_a_folder_by_case() {
    LibraryFixture::empty()
        .file("Vendor/Pack/WAV/Kick 01.wav", b"wav")
        .file("Vendor/Pack/wav", b"no extension");
}

#[test]
#[should_panic(expected = "differs only by case")]
fn fixture_refuses_a_folder_that_clashes_with_another_folder_by_case() {
    LibraryFixture::empty()
        .file("Vendor/Pack/Maschine/Kick 01.wav", b"wav")
        .file("Vendor/Pack/maschine/Kick 02.wav", b"wav");
}

#[test]
fn fixture_allows_writing_the_same_path_twice() {
    let library = LibraryFixture::empty()
        .file("Vendor/Pack/Kick.wav", b"one")
        .file("Vendor/Pack/Kick.wav", b"two");
    assert_eq!(
        fs::read(library.root().join("Vendor/Pack/Kick.wav")).unwrap(),
        b"two"
    );
}
