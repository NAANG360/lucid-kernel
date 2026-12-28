AARCH64_TARGET := aarch64-unknown-none-softfloat
X86_64_TARGET  := x86_64-unknown-none

.PHONY: all build-aarch64 build-x86_64 run-aarch64 clean

all: build-aarch64 build-x86_64

build-aarch64:
	cargo objcopy --release --target $(AARCH64_TARGET) -- -O binary target/lucid-aarch64-Image

build-x86_64:
	cargo build --release --target $(X86_64_TARGET)

run-aarch64: build-aarch64
	qemu-system-aarch64 \
		-M virt \
		-cpu cortex-a53 \
		-m 512M \
		-nographic \
		-kernel target/lucid-aarch64-Image

clean:
	cargo clean
