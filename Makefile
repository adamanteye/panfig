WASM_TARGET = wasm32-unknown-unknown
# prefer the project-local toolchain when installed, including in release builds.
export PATH := $(CURDIR)/target/toolchain/bin:$(PATH)
# Typst supports standard SIMD from 0.14. pass the same target to all three plugins.
export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS += -C target-feature=+simd128
WASM_FEATURES = --enable-simd --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals

.PHONY: all wasm tex eps check package
all: wasm tex eps

wasm:
	cargo build --locked --release -p panfig --target $(WASM_TARGET)
	wasm-opt -O3 $(WASM_FEATURES) \
		-o panfig.wasm target/$(WASM_TARGET)/release/panfig.wasm

eps:
	cargo build --locked --release -p panfig-eps --target $(WASM_TARGET)
	# drop pscat's browser API and keep only the Typst plugin entry point.
	wasm-metadce $(WASM_FEATURES) -f eps/exports.json \
		target/$(WASM_TARGET)/release/panfig_eps.wasm -o target/eps.wasm
	wasm-opt -O3 $(WASM_FEATURES) target/eps.wasm -o eps.wasm
	python3 eps/notices.py

tex:
	python3 tex/build.py

check:
	cargo test --locked --workspace
	typst compile --root . tests/stream.typ target/stream.pdf
	typst compile --root . tests/figures.typ target/figures.pdf
	typst compile --root . tests/eps.typ target/eps.pdf
	python3 tests/diagnostics.py

package: all
	tar -czf target/package.tar.gz --transform 's,^,panfig/,' \
		typst.toml lib.typ README.md LICENSE \
		panfig.wasm latex.wasm rust-tikz.LICENSE eps.wasm pscat.LICENSE \
		$$(git ls-files examples)
