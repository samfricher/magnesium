use std::fs;
#[cfg(unix)]
use std::path::Path;
#[cfg(unix)]
use std::process::Command;

use crate::support::TestEnvironment;

#[test]
fn native_binary_reports_version_without_touching_personal_state() {
    let environment = TestEnvironment::from_fixture("basic").expect("create test environment");

    let output = environment
        .command()
        .arg("--version")
        .output()
        .expect("run magnesium binary");

    assert!(output.status.success());
    let expected = match option_env!("MAGNESIUM_BUILD_COMMIT").map(str::trim) {
        Some(commit) if !commit.is_empty() => {
            format!("magnesium {}+{commit}\n", env!("CARGO_PKG_VERSION"))
        }
        _ => format!("magnesium {}\n", env!("CARGO_PKG_VERSION")),
    };
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
    assert!(output.stderr.is_empty());
    assert!(environment.workspace.join("lesson.md").is_file());
    assert!(directory_is_empty(&environment.global_data));
}

#[test]
fn help_lists_only_the_reserved_public_commands() {
    let environment = TestEnvironment::from_fixture("nested").expect("create test environment");
    let output = environment
        .command()
        .arg("--help")
        .output()
        .expect("run magnesium help");

    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).expect("help is UTF-8");
    for command in ["init", "info", "digest", "searchable"] {
        assert!(help.contains(command), "help omitted {command}");
    }
    for forbidden in ["_internal", "chat", "trace", "unlink", "link"] {
        assert!(!help.contains(forbidden), "help exposed {forbidden}");
    }
    assert!(environment.workspace.join("child/topic.md").is_file());
    assert!(directory_is_empty(&environment.global_data));
}

fn directory_is_empty(path: &std::path::Path) -> bool {
    fs::read_dir(path)
        .expect("read isolated directory")
        .next()
        .is_none()
}
