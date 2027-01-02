# The game's art and fonts are its own: copied from the unpacked game, never committed.
UI = ../base/data_001/gfx/ui
ART = $(UI)/skin
FONTS = ../base/data_014/gfx/fonts
# The loose one the game reads: that in the archive has thin Russian letters
TITLES = $(HOME)/.local/share/Steam/steamapps/common/Battle\ Brothers/data/gfx/fonts/cinzel
# The middle of popup_full.png
PAPER = $(HOME)/projects/love/gfx/parchment.png
SKIN = dialog_background_01 main_menu_logo barber_textbox text_input_300x40_default \
	text_input_300x40_selected slider_button arrow_left arrow_right
CACHE = $(HOME)/.cache/bbm-launcher
# Else cargo takes the number of jobs from make
JOBS = env -u MAKEFLAGS -u MFLAGS nice -n 10
# The launcher tells when it was built
fast build-fast build build-win7 stream stream-win: export BUILT := $(shell date "+%F %H:%M")
CRT = -C target-feature=+crt-static
WIN7 = x86_64-win7-windows-msvc
LINUX = x86_64-unknown-linux-gnu

# The programs lie here
run:
	./smithy

# Launchers take each build from the catalog themselves
fast: skin
	$(MAKE) -j 2 look build-fast
	cp --remove-destination $(CACHE)/target/fast/smithy .
	python3 publish.py linux smithy

build-fast:
	$(JOBS) cargo build --profile fast -j 8

# Paddings, lines, colors and pictures. Nothing is published without it.
look: skin
	python3 -m pytest -q -p no:cacheprovider tests/test_ui.py
	$(JOBS) cargo test -j 8 lines

# For Linux of 2018 and newer: glibc can't be linked in, as the window's libraries are loaded by it.
# Needs zig and cargo-zigbuild.
build: skin
	export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="$(REMAP)" && \
		$(JOBS) $(HOME)/.cargo/bin/cargo-zigbuild zigbuild --release -j 8 \
		--target $(LINUX).2.28 --target-dir $(CACHE)/target-old

test: skin
	$(JOBS) cargo test -j 8
	python3 -m pytest -q -p no:cacheprovider tests catalog_build

skin: Makefile icon.py icon.png backs.py
	mkdir -p skin/fonts
	cp $(SKIN:%=$(ART)/%.png) skin/
	cp $(TITLES)/Cinzel-Bold.ttf $(FONTS)/free_universal/FreeUniversal-BoldItalic.ttf \
		$(FONTS)/free_universal/FreeUniversal-{Regular,Bold,Italic}-edited.ttf skin/fonts/
	cp $(PAPER) skin/
	python3 icon.py skin/icon
	python3 backs.py $(UI) skin
	touch skin

catalog/catalog.json:
	python3 catalog_build/build.py catalog

catalog:
	python3 catalog_build/build.py catalog

# For Windows 7 and newer
build-win7: skin
	. ~/vm/win7/env.sh && export CARGO_HOME=~/.cargo && \
		export CARGO_TARGET_X86_64_WIN7_WINDOWS_MSVC_RUSTFLAGS="$(CRT) $(REMAP)" && \
		$(JOBS) cargo xwin build --release -j 8 -Z build-std=std,panic_abort \
		--target $(WIN7) --target-dir $(CACHE)/target-win7

win7: skin
	$(MAKE) -j 2 look build-win7
	cp $(CACHE)/target-win7/$(WIN7)/release/smithy.exe .
	python3 publish.py windows smithy.exe

# Two show each other their screens. Apart from the launcher, which brings it in the developer's
# mode.
STREAM = --manifest-path stream/Cargo.toml --profile fast -j $(or $(J),8)
stream: skin
	$(JOBS) cargo build $(STREAM) --target-dir $(CACHE)/target-stream
	python3 publish.py stream linux $(CACHE)/target-stream/fast/smithy-stream "$(BUILT)"

stream-win: skin
	. ~/vm/win7/env.sh && export CARGO_HOME=~/.cargo && \
		export CARGO_TARGET_X86_64_WIN7_WINDOWS_MSVC_RUSTFLAGS="$(CRT) $(REMAP)" && \
		$(JOBS) cargo xwin build $(STREAM) -Z build-std=std,panic_abort --target $(WIN7) \
		--target-dir $(CACHE)/target-stream-win
	python3 publish.py stream windows \
		$(CACHE)/target-stream-win/$(WIN7)/fast/smithy-stream.exe "$(BUILT)"

test-stream: skin
	$(JOBS) cargo test --manifest-path stream/Cargo.toml -j $(or $(J),8) \
		--target-dir $(CACHE)/target-stream

# BBM_CATALOG=https://... make release, with DRY=--dry-run nothing is published.
# Not by GitHub Actions: skin/ is made of the game's art, which can't be in the repo.
release: export REMAP = --remap-path-prefix=$(HOME)=/home
release:
	python3 release.py check
	$(MAKE) look
	$(MAKE) build
	$(MAKE) build-win7
	python3 release.py publish $(DRY) $(CACHE)/target-old/$(LINUX)/release/smithy \
		$(CACHE)/target-win7/$(WIN7)/release/smithy.exe

SHELL = /bin/bash
.PHONY: stream stream-win test-stream
.PHONY: run fast build-fast look build build-win7 test catalog win7 release
