.PHONY: build release run dry-run plain test clippy fmt check clean install

build:
	cargo build

release:
	cargo build --release

run:
	cargo run --release

dry-run:
	cargo run --release -- --dry-run

plain:
	cargo run --release -- --plain

test:
	cargo test --release

clippy:
	cargo clippy --release -- -D warnings

fmt:
	cargo fmt

check: fmt clippy test

clean:
	cargo clean

install:
	cargo install --path .
