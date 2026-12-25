# Contributing to Magnesium

You need the Rust toolchain that `rust-toolchain.toml` pins, Python 3.11 or later, and Node 22 for `app/`.

```sh
python3 ci/check.py              # the core (fmt, clippy, tests), the Python tools and the docs
sh app/scripts/check.sh          # the study window; --pages, --rust, --headless or --window for one part
sh scripts/gate.sh --fast        # quick checks of what you changed
sh scripts/gate.sh               # everything your changes need before a merge
```

Name `core`, `scripts`, `yardstick` or `docs` after `ci/check.py` to run one part. For one test, use `cargo test --lib <module>` or `cargo test --test it <name>`. A new file in `tests/it/` needs a `mod` line in `tests/it/main.rs`. GitHub Actions runs the same checks on Linux for each pull request, on macOS as well once it is merged, and on every supported system after a push to `main`.

Development builds leave out debug info; set `CARGO_PROFILE_DEV_DEBUG=line-tables-only` when a backtrace needs line numbers.

## Rules

- Never commit anybody's learning history or personal settings. Never set `MAGNESIUM_UNSAFE_NO_SYNC=1` outside tests: it stops records from being flushed to disk.
- What the tutor is told is in `src/workspace/learning/` and `claude-plugin/`.
- One issue for each pull request, on a branch named `<type>/<issue>-<short-description>`. Use `feat`, `fix`, `refactor`, `test`, `docs` or `chore`, in a subject under 72 characters, and end the body with `Closes #N` or `Refs #N`.
- `sh scripts/land.sh <number>` merges: it gates the exact files and squashes them in. `sh scripts/install-gate.sh` says whether the result is safe to install.

## Releases

1. Raise `version` in `Cargo.toml`: the minor number for features, the patch number for fixes. Change the same version where `git grep -lF <old> -- claude-plugin tests app ':!*.lock' ':!app/package-lock.json'` finds it, and run `cargo build`.
2. Merge that, then publish it: `gh release create vX.Y.Z --target <commit> --generate-notes`.
3. For the Mac download, run `.github/workflows/mac-download.yml` on `main` with the tag `vX.Y.Z-rc.N`. Try a copy downloaded in a browser, as the [README](README.md#download) says, then publish the draft by hand.
