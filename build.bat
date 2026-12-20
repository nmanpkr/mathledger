@echo off
cargo build --manifest-path "%~dp0Cargo.toml" --release --workspace --locked
exit /b %errorlevel%
