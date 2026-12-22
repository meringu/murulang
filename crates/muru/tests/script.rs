//! A program that is started by its name

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

#[test]
fn a_file_starts_by_its_name() {
    let muru = Path::new(env!("CARGO_BIN_EXE_muru"));
    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("greet.muru");
    let source = "#!/usr/bin/env muru\nimport std/bytes\nimport std/io\nmain!(names) =\n  io.print!(bytes.join(names, \"+\"))\n  3\n";
    std::fs::write(&file, source).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", muru.parent().unwrap().display(), std::env::var("PATH").unwrap());
    let done = Command::new(&file).args(["a b", "c"]).env("PATH", path).output().unwrap();
    assert_eq!((&done.stdout[..], done.status.code()), (&b"a b+c"[..], Some(3)), "{done:?}");
}
