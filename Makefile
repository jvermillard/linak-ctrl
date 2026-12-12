PREFIX ?= $(HOME)/.local
AUTOSTART ?= $(HOME)/.config/autostart

.PHONY: build test install uninstall

build:
	cargo build --release

test:
	cargo test

# Installs the binary and starts it at every login.
install: build
	BIN=target/release/linak-ctrl PREFIX=$(PREFIX) AUTOSTART=$(AUTOSTART) packaging/install.sh

uninstall:
	PREFIX=$(PREFIX) AUTOSTART=$(AUTOSTART) packaging/install.sh --uninstall
