.PHONY: fmt fmt-check lint test check build audit

fmt:
	cargo fmt --all

fmt-check:
	cargo fmt --all -- --check

lint:
	cargo clippy --all-targets --all-features --locked -- -D warnings

test:
	INSTA_UPDATE=no cargo test --all-features --locked

check: fmt-check lint test

build:
	cargo build --release --locked

audit:
	cargo audit
