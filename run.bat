@echo off
cargo run --manifest-path "%~dp0Cargo.toml" --release --locked -p mathres-studio -- %*
exit /b %errorlevel%
