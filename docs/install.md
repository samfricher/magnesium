# Install Magnesium

This guide is for a coding agent. The user handed you this repository and asked you to install Magnesium. Follow the steps in order, and run each check. If a check fails, stop and tell the user what failed.

You are installing a command-line program, `magnesium`, and a plugin for Claude Code. It runs with the user's privileges and writes only to the folders that step 4 names. It is built and tested for Claude Code only. If the user wants it in another agent, tell them that no other agent is supported.

## 1. Ask before you install anything

The build in step 3 needs no permission. Ask before every other install, before you change the user's shell profile, and before you copy a file into a folder on their `PATH`. Say in one sentence what it is for. If the user says no, accept it, say what the fallback is, and go on.

## 2. Prerequisites

| Tool | What it is for | Check |
| --- | --- | --- |
| Rust, through rustup | Builds Magnesium. rustup fetches the version that `rust-toolchain.toml` pins on the first build | `cargo --version` |
| Git | Gets the newest release, now and at each update | `git --version` |
| Git Bash (Windows only) | Claude Code runs Magnesium's hooks through it. PowerShell alone does not work | `bash --version`, from a Git Bash prompt |

## 3. Build the newest release

Build the newest release, not `main`, which can hold changes that are not released yet. In a clone of `https://github.com/samfricher/magnesium.git`, run:

```sh
git fetch --tags
TAG=$(git tag --no-column --sort=-v:refname | grep -Ex 'v[0-9]+\.[0-9]+\.[0-9]+' | head -1)
echo "$TAG"
git checkout "$TAG"
```

If it prints no tag, stop and tell the user that Magnesium has no release yet. Tags with a suffix, such as `v0.3.0-rc.1`, are not releases. Git reports a detached HEAD, which is expected.

The files on disk are now the release's own. Open its copy of `docs/install.md`, follow that one from here on, and run:

```sh
cargo build --locked --release
```

The program is `target/release/magnesium`, or `target\release\magnesium.exe` on Windows. Claude Code starts it by name, so put it on the user's `PATH`. Ask first, then copy it into a folder that is already there, such as `~/.local/bin` on macOS or Linux, where Magnesium's Mac app also puts it. Or add `target/release` to `PATH` in their shell profile.

Check: in a new terminal, `magnesium --version` prints the version number in the tag.

## 4. Set up a study folder

Ask the user which folder holds their course, and run `magnesium init` in it. It writes:

- `.magnesium/` in the study folder, with the learning history (`record.sqlite`), the search cache and `config.toml`.
- `.claude/settings.local.json` in the study folder. It turns the plugin on for this folder only, and lets Magnesium's own tools and skills run without a prompt.
- The plugin, in a folder for this user: `~/Library/Application Support/magnesium` on macOS, `$XDG_DATA_HOME/magnesium` or `~/.local/share/magnesium` on Linux, and `%LOCALAPPDATA%\magnesium` on Windows.
- One `extraKnownMarketplaces` entry in `~/.claude/settings.json`, or in `$CLAUDE_CONFIG_DIR/settings.json`. It names the plugin folder and turns nothing on.
- In a Git repository, lines for `.magnesium/` and `**/.claude/settings.local.json` in `.git/info/exclude`.

Check: in a new Claude Code session in the study folder, ask "What is due today?": Claude calls Magnesium's `turn` tool before it answers.

## 5. Optional tools

Ask about each one, and install it the way this system installs software.

| Tool | What it adds | Without it |
| --- | --- | --- |
| tectonic | Practice papers as PDFs with real mathematical notation | The tutor writes papers in Markdown or HTML |
| A HEIC converter | Reads the photos an iPhone takes of handwritten answers | The user sends PDF or JPEG files |

Write each answer, `"installed"` or `"declined"`, at the end of the study folder's `.magnesium/config.toml`, so that the tutor does not ask again. Leave the lines above it as they are:

```toml
[tools]
tectonic = "installed"
heic = "declined"
```

## 6. Update

Do step 3 again, then run `magnesium init` in each study folder and start a new Claude Code session there.

## 7. Report

Tell the user what `magnesium --version` prints, which study folders you set up, which optional tools were installed or declined, and anything you could not do, and why. On Windows, add that the tests pass there, but nobody has run the full learning loop yet.
