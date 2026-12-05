#
# SPDX-FileCopyrightText: Copyright 2026 Edgecast Cloud LLC.
# SPDX-License-Identifier: MIT
#
# Makefile for the tools: nvsmi and uvmtest, and the nvrm crate they share.
#
#   gmake            build for this machine and cross-build for aarch64
#   gmake native     build for this machine
#   gmake aarch64    cross-build for aarch64-unknown-illumos
#   gmake check      run the unit tests on this machine
#
# build.rs generates the bindings from the driver headers with bindgen, which
# needs libclang (LLVM), and checks them against the target C compiler.
#

NV_ROOT         ?= $(abspath ../..)
CARGO           ?= cargo
LLVM            ?= /opt/ooce/llvm-19
OUT             ?= _out
JOBS            ?= 8

CROSS           ?= /build/arm64-gate/build/cross/bin/aarch64-unknown-solaris2.11-
SYSROOT         ?= /build/joyent-arm64/illumos-joyent/proto/root_aarch64

A64             := aarch64-unknown-illumos
A64_ENV         := aarch64_unknown_illumos

export NV_ROOT
export LIBCLANG_PATH ?= $(LLVM)/lib
export CLANG_PATH ?= $(LLVM)/bin/clang

CARGO_BUILD     := $(CARGO) build --release --locked -j $(JOBS) \
                   --target-dir $(OUT)

.DEFAULT_GOAL   := all
.PHONY: all native aarch64 check clean

all: native aarch64

native:
	$(CARGO_BUILD)

# aarch64-unknown-illumos has no prebuilt std, so std is built from rust-src.
aarch64: export RUSTC_BOOTSTRAP := 1
aarch64: export CARGO_TARGET_AARCH64_UNKNOWN_ILLUMOS_LINKER := $(CROSS)gcc
aarch64: export CARGO_TARGET_AARCH64_UNKNOWN_ILLUMOS_RUSTFLAGS := \
    -C link-arg=--sysroot=$(SYSROOT)
aarch64: export CC_$(A64_ENV) := $(CROSS)gcc
aarch64: export CFLAGS_$(A64_ENV) := --sysroot=$(SYSROOT)
aarch64: export BINDGEN_EXTRA_CLANG_ARGS_$(A64_ENV) := --sysroot=$(SYSROOT)
aarch64:
	$(CARGO_BUILD) --target $(A64) -Zbuild-std=std,panic_abort

check:
	$(CARGO) test --locked -j $(JOBS) --target-dir $(OUT)

clean:
	rm -rf $(OUT)
