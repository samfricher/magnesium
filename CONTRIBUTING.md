# Contributing to Magnesium

## Prerequisites & Checks

Requires the Rust toolchain pinned in `rust-toolchain.toml`, Python 3.11+, and Node 22 (for `app/`).

```sh
python3 ci/check.py              # core (fmt, clippy, cargo test), python, docs
app/scripts/check.sh             # study window (--pages, --rust, or --window)
app/scripts/prove.sh             # runs only checks affected by your diff
```

- Pass `core`, `python`, or `docs` to `ci/check.py` to narrow scope (`--list`, `--offline`).
- Run targeted Rust tests with `cargo test --lib <module>` or `cargo test --test it <name>`. New integration test files under `tests/it/` need a `mod` line in `tests/it/main.rs`.
- GitHub Actions (`.github/workflows/ci.yml`) runs `ci/check.py` and `app/scripts/check.sh` automatically on pull requests and pushes to `main` and `rebuild` (Linux + macOS), plus the full cross-OS matrix on branch pushes or manual dispatch.

## Rules

- **Safety & data:** Never set `MAGNESIUM_UNSAFE_NO_SYNC=1` outside tests (it disables disk flushes). Never commit personal learning history or personal config. An ignored test is not a pass.
- **Instructions:** Tutor prompts live in `src/workspace/learning/`. New files need an entry in `src/workspace/learning/manifest.json`.
- **Workflow:** Start from a public issue; one issue per PR on `<type>/<issue>-<short-description>`. Add regression tests, update docs, and get an independent review before merging.
- **Commits & merges:** Squash-merge into `main` using a conventional subject (`feat`, `fix`, `refactor`, `test`, `docs`, `chore`, under 72 chars) and end the body with `Closes #N` or `Refs #N`.

## Releases

1. Bump `version` in `Cargo.toml` (pre-1.0: minor for features/behavior changes, patch for fixes).
2. Update matching version strings (`git grep -lF <old> -- claude-plugin tests app ':!*.lock' ':!app/package-lock.json'`) and run `cargo build` to update `Cargo.lock`.
3. Merge the version-bump PR (`Refs #N`), then tag and publish the merge commit (see [docs/install.md](docs/install.md)):
   ```sh
   gh release create vX.Y.Z --target <squash-commit-sha> --generate-notes
   ```
4. **Mac DMG:** Manually run `.github/workflows/mac-download.yml` on `main` with tag `vX.Y.Z-rc.N` (built by `app/scripts/package.sh`). Test a browser-downloaded copy ([Download](README.md#download)), then publish the draft manually.
