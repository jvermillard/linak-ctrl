PREFIX ?= $(HOME)/.local
AUTOSTART ?= $(HOME)/.config/autostart

.PHONY: build test install uninstall

build:
	cargo build --release

test:
	cargo test

# Installs the binary and starts it at every GNOME login.
install: build
	install -Dm755 target/release/linak-ctrl $(PREFIX)/bin/linak-ctrl
	install -Dm644 packaging/linak-ctrl.desktop $(AUTOSTART)/linak-ctrl.desktop
	sed -i 's|^Exec=.*|Exec=$(PREFIX)/bin/linak-ctrl|' $(AUTOSTART)/linak-ctrl.desktop

uninstall:
	rm -f $(PREFIX)/bin/linak-ctrl $(AUTOSTART)/linak-ctrl.desktop
