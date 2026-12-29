# Contributing

1. Install Node 22 or newer and stable Rust, then run `bash scripts/setup.sh` once.
2. Turn on the repository hooks: `git config core.hooksPath scripts/hooks`.
3. Make your change, with a test that fails without it.
4. Run `bash scripts/check.sh`. It is the same gate CI runs, and it must pass before every commit.

If port 4321 is taken on your machine, set `E2E_PORT` to a free port before running the gate.

Changing what the engine outputs also changes the golden files. Rewrite them with `UPDATE_GOLDEN=1 cargo test -p aether-core`, read the difference, and say in the commit body why the output changed.

Changing what a seal covers changes `results/seal-drill.json`. Rewrite it with `cargo run -p aether-cli -- drill fixtures/pages --out results/seal-drill.json`.

Zig is optional. With Zig 0.14 on `PATH`, the gate also runs `cargo test -p aether-core --features zig-accel`.

Commits follow [Conventional Commits](https://www.conventionalcommits.org).
