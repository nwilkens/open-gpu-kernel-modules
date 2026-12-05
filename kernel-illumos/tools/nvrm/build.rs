// SPDX-FileCopyrightText: Copyright 2026 Edgecast Cloud LLC.
// SPDX-License-Identifier: MIT
//
// Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software and associated documentation files (the "Software"),
// to deal in the Software without restriction, including without limitation
// the rights to use, copy, modify, merge, publish, distribute, sublicense,
// and/or sell copies of the Software, and to permit persons to whom the
// Software is furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in
// all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL
// THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
// FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
// DEALINGS IN THE SOFTWARE.

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Structures handed to the driver.  Each gets a `Pod` impl and a size
/// assertion against the target C compiler.
const ABI_TYPES: &[&str] = &[
    "nv_ioctl_rm_api_version_t",
    "nv_ioctl_status_code_t",
    "nv_ioctl_xfer_t",
    "nv_ioctl_card_info_t",
    "NVOS00_PARAMETERS",
    "NVOS21_PARAMETERS",
    "NVOS54_PARAMETERS",
    "NV0080_ALLOC_PARAMETERS",
    "NV2080_ALLOC_PARAMETERS",
    "NV0000_CTRL_GPU_GET_PROBED_IDS_PARAMS",
    "NV0000_CTRL_GPU_GET_PCI_INFO_PARAMS",
    "NV0000_CTRL_GPU_GET_ID_INFO_V2_PARAMS",
    "NV2080_CTRL_GPU_GET_NAME_STRING_PARAMS",
    "NV2080_CTRL_FB_GET_INFO_V2_PARAMS",
    "NV2080_CTRL_THERMAL_SYSTEM_EXECUTE_V2_PARAMS",
    "NV2080_CTRL_PERF_GET_GPUMON_PERFMON_UTIL_SAMPLES_V2_PARAMS",
    "NV2080_CTRL_GPU_GET_PIDS_PARAMS",
    "NV2080_CTRL_GPU_GET_PID_INFO_PARAMS",
    "NV0000_CTRL_GPU_GET_UUID_FROM_GPU_ID_PARAMS",
];

/// UVM ioctls.  The argument type of each is the name with _PARAMS added;
/// UVM copies sizeof of that type and carries no size in the command.
const UVM_CALLS: &[&str] = &[
    "UVM_INITIALIZE",
    "UVM_REGISTER_GPU",
    "UVM_UNREGISTER_GPU",
    "UVM_TEST_GET_GPU_REF_COUNT",
    "UVM_TEST_PMM_QUERY",
    "UVM_TEST_PMM_QUERY_PMA_STATS",
    "UVM_TEST_GET_GPU_TIME",
    "UVM_TEST_RNG_SANITY",
    "UVM_TEST_RB_TREE_DIRECTED",
    "UVM_TEST_RANGE_TREE_DIRECTED",
    "UVM_TEST_RANGE_ALLOCATOR_SANITY",
    "UVM_TEST_PERF_UTILS_SANITY",
    "UVM_TEST_KVMALLOC",
    "UVM_TEST_PAGE_TREE",
    "UVM_TEST_RM_MEM_SANITY",
    "UVM_TEST_HOST_SANITY",
    "UVM_TEST_TRACKER_SANITY",
    "UVM_TEST_PUSH_SANITY",
    "UVM_TEST_CE_SANITY",
    "UVM_TEST_MEM_SANITY",
];

/// (ioctl constant from wrapper.h, escape number, argument type)
const IOCTLS: &[(&str, &str, &str)] = &[
    (
        "NVRM_IOC_CHECK_VERSION_STR",
        "NV_ESC_CHECK_VERSION_STR",
        "nv_ioctl_rm_api_version_t",
    ),
    ("NVRM_IOC_XFER", "NV_ESC_IOCTL_XFER_CMD", "nv_ioctl_xfer_t"),
    (
        "NVRM_IOC_STATUS_CODE",
        "NV_ESC_STATUS_CODE",
        "nv_ioctl_status_code_t",
    ),
    ("NVRM_IOC_RM_ALLOC", "NV_ESC_RM_ALLOC", "NVOS21_PARAMETERS"),
    ("NVRM_IOC_RM_FREE", "NV_ESC_RM_FREE", "NVOS00_PARAMETERS"),
    (
        "NVRM_IOC_RM_CONTROL",
        "NV_ESC_RM_CONTROL",
        "NVOS54_PARAMETERS",
    ),
];

const VARS: &[&str] = &[
    "NV_IOCTL_MAGIC",
    "NV_ESC_CHECK_VERSION_STR",
    "NV_ESC_IOCTL_XFER_CMD",
    "NV_ESC_CARD_INFO",
    "NV_MAX_DEVICES",
    "NV_ESC_STATUS_CODE",
    "NV_ESC_RM_ALLOC",
    "NV_ESC_RM_FREE",
    "NV_ESC_RM_CONTROL",
    "NV_RM_API_VERSION_CMD_STRICT",
    "NV_RM_API_VERSION_REPLY_RECOGNIZED",
    "NV01_ROOT_CLIENT",
    "NV01_DEVICE_0",
    "NV20_SUBDEVICE_0",
    "NV0000_CTRL_GPU_INVALID_ID",
    "NV0000_CTRL_CMD_GPU_GET_PROBED_IDS",
    "NV0000_CTRL_CMD_GPU_GET_PCI_INFO",
    "NV0000_CTRL_CMD_GPU_GET_ID_INFO_V2",
    "NV0000_CTRL_CMD_GPU_GET_UUID_FROM_GPU_ID",
    "NV2080_CTRL_CMD_GPU_GET_NAME_STRING",
    "NV2080_CTRL_CMD_FB_GET_INFO_V2",
    "NV2080_CTRL_FB_INFO_MAX_LIST_SIZE",
    "NV2080_CTRL_FB_INFO_INDEX_IS_ZERO_FB",
    "NV2080_CTRL_FB_INFO_INDEX_TOTAL_RAM_SIZE",
    "NV2080_CTRL_FB_INFO_INDEX_HEAP_SIZE",
    "NV2080_CTRL_FB_INFO_INDEX_HEAP_FREE",
    "NV2080_CTRL_CMD_THERMAL_SYSTEM_EXECUTE_V2",
    "THERMAL_SYSTEM_API_VER",
    "THERMAL_SYSTEM_API_REV",
    "NV2080_CTRL_THERMAL_SYSTEM_EXECUTE_FLAGS_IGNORE_FAIL",
    "NV2080_CTRL_THERMAL_SYSTEM_GET_INFO_SENSORS_AVAILABLE_OPCODE",
    "NV2080_CTRL_THERMAL_SYSTEM_GET_STATUS_SENSOR_READING_OPCODE",
    "NV2080_CTRL_CMD_PERF_GET_GPUMON_PERFMON_UTIL_SAMPLES_V2",
    "NV2080_CTRL_GPUMON_SAMPLE_TYPE_PERFMON_UTIL",
    "NV2080_CTRL_CMD_GPU_GET_PIDS",
    "NV2080_CTRL_GPU_GET_PIDS_ID_TYPE_CLASS",
    "NV2080_CTRL_CMD_GPU_GET_PID_INFO",
    "NV2080_CTRL_GPU_PID_INFO_INDEX_VIDEO_MEMORY_USAGE",
];

fn clang_triple(target: &str) -> &str {
    match target {
        "aarch64-unknown-illumos" => "aarch64-unknown-solaris2.11",
        "x86_64-unknown-illumos" => "x86_64-pc-solaris2.11",
        other => other,
    }
}

fn target_env(name: &str, target: &str) -> Option<String> {
    let key = format!("{name}_{}", target.replace('-', "_"));
    println!("cargo:rerun-if-env-changed={key}");
    env::var(key).ok()
}

fn driver_version(nv_root: &Path) -> String {
    let path = nv_root.join("version.mk");
    println!("cargo:rerun-if-changed={}", path.display());
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let version = text
        .lines()
        .find_map(|l| {
            let mut words = l.split_whitespace();
            (words.next() == Some("NVIDIA_VERSION") && words.next() == Some("="))
                .then(|| words.next())
                .flatten()
        })
        .expect("NVIDIA_VERSION not found in version.mk");
    assert!(
        version.len() < 64 && version.bytes().all(|b| b.is_ascii_graphic()),
        "unexpected NVIDIA_VERSION {version:?}"
    );
    version.to_string()
}

fn status_table(sdk_inc: &Path, out: &Path) {
    let path = sdk_inc.join("nvstatuscodes.h");
    println!("cargo:rerun-if-changed={}", path.display());
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));

    let mut consts = String::new();
    let mut table = String::from("pub const NAMES: &[(u32, &str)] = &[\n");
    let mut count = 0;
    for line in text.lines() {
        let Some(args) = line
            .trim_start()
            .strip_prefix("NV_STATUS_CODE")
            .and_then(|r| r.trim_start().strip_prefix('('))
        else {
            continue;
        };
        let mut args = args.split(',').map(str::trim);
        let (Some(name), Some(code)) = (args.next(), args.next()) else {
            panic!("cannot parse {line:?}");
        };
        let code = code
            .strip_prefix("0x")
            .and_then(|h| u32::from_str_radix(h, 16).ok())
            .unwrap_or_else(|| panic!("cannot parse {line:?}"));
        assert!(
            name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
            "cannot parse {line:?}"
        );
        writeln!(consts, "pub const {name}: u32 = {code:#010x};").unwrap();
        writeln!(table, "    ({code:#010x}, \"{name}\"),").unwrap();
        count += 1;
    }
    assert!(count > 0, "no status codes in {}", path.display());
    table.push_str("];\n");
    fs::write(out.join("status.rs"), consts + &table).unwrap();
}

/// Has the target C compiler evaluate `exprs` and returns the values, read
/// from its assembly output so that nothing has to run on the target.
fn cc_values(
    cc: &str,
    cflags: &[String],
    wrapper: &Path,
    exprs: &[(String, String)],
    out: &Path,
) -> Vec<u64> {
    let mut src = format!("#include \"{}\"\n", wrapper.display());
    for (name, expr) in exprs {
        writeln!(src, "const unsigned long long nvrm_abi_{name} = {expr};").unwrap();
    }
    let c = out.join("abi_check.c");
    let s = out.join("abi_check.s");
    fs::write(&c, src).unwrap();

    let status = Command::new(cc)
        .args(cflags)
        .args(["-std=gnu11", "-O0", "-S", "-o"])
        .arg(&s)
        .arg(&c)
        .status()
        .unwrap_or_else(|e| panic!("cannot run {cc}: {e}"));
    assert!(status.success(), "{cc} failed on {}", c.display());

    let asm = fs::read_to_string(&s).unwrap();
    let lines: Vec<&str> = asm.lines().map(str::trim).collect();
    exprs
        .iter()
        .map(|(name, _)| {
            let label = format!("nvrm_abi_{name}:");
            let at = lines
                .iter()
                .position(|l| *l == label)
                .unwrap_or_else(|| panic!("{label} not in {}", s.display()));
            lines[at + 1..]
                .iter()
                .take(4)
                .find_map(|l| {
                    let mut words = l.split_whitespace();
                    matches!(words.next(), Some(".quad" | ".xword" | ".8byte"))
                        .then(|| words.next())
                        .flatten()
                        .and_then(|v| v.parse::<u64>().ok())
                })
                .unwrap_or_else(|| panic!("no value after {label} in {}", s.display()))
        })
        .collect()
}

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let target = env::var("TARGET").unwrap();
    let host = env::var("HOST").unwrap();

    println!("cargo:rerun-if-env-changed=NV_ROOT");
    let nv_root = env::var("NV_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| manifest.join("../../.."));
    let nv_root = nv_root
        .canonicalize()
        .unwrap_or_else(|e| panic!("{}: {e}", nv_root.display()));

    let sdk_inc = nv_root.join("src/common/sdk/nvidia/inc");
    let includes = [
        sdk_inc.clone(),
        nv_root.join("kernel-open/common/inc"),
        nv_root.join("src/nvidia/arch/nvalloc/unix/include"),
        nv_root.join("kernel-open/nvidia-uvm"),
    ];
    let include_args: Vec<String> = includes
        .iter()
        .map(|d| format!("-I{}", d.display()))
        .collect();
    println!("cargo:rerun-if-changed=wrapper.h");
    let mut header = format!(
        "#include \"{}\"\nenum nvrm_uvm_ioc {{\n",
        manifest.join("wrapper.h").display()
    );
    for call in UVM_CALLS {
        writeln!(header, "    NVRM_UVM_IOC_{call} = {call},").unwrap();
    }
    header.push_str("};\n");
    let wrapper = out.join("nvrm_gen.h");
    fs::write(&wrapper, header).unwrap();

    println!(
        "cargo:rustc-env=NVRM_DRIVER_VERSION={}",
        driver_version(&nv_root)
    );
    status_table(&sdk_inc, &out);

    let mut builder = bindgen::Builder::default()
        .header(wrapper.to_str().unwrap())
        .clang_arg(format!("--target={}", clang_triple(&target)))
        .clang_args(&include_args)
        .use_core()
        .layout_tests(true)
        .derive_debug(false)
        .derive_default(false)
        .prepend_enum_name(false)
        .allowlist_type("nvrm_.*")
        .parse_callbacks(Box::new(bindgen::CargoCallbacks::new()));
    for t in ABI_TYPES {
        builder = builder.allowlist_type(format!("^{t}$"));
    }
    for call in UVM_CALLS {
        builder = builder.allowlist_type(format!("^{call}_PARAMS$"));
    }
    for v in VARS {
        builder = builder.allowlist_var(format!("^{v}$"));
    }
    let bindings = builder.generate().expect("bindgen failed");
    bindings.write_to_file(out.join("bindings.rs")).unwrap();

    let cc = target_env("CC", &target).unwrap_or_else(|| {
        assert!(host == target, "set CC_{}", target.replace('-', "_"));
        "gcc".to_string()
    });
    let mut cflags: Vec<String> = target_env("CFLAGS", &target)
        .map(|f| f.split_whitespace().map(String::from).collect())
        .unwrap_or_default();
    cflags.extend(include_args);

    let mut exprs: Vec<(String, String)> = ABI_TYPES
        .iter()
        .map(|t| (format!("sizeof_{t}"), format!("sizeof ({t})")))
        .collect();
    exprs.extend(
        IOCTLS
            .iter()
            .map(|(ioc, _, _)| (ioc.to_string(), format!("(unsigned int){ioc}"))),
    );
    for call in UVM_CALLS {
        exprs.push((
            format!("sizeof_{call}_PARAMS"),
            format!("sizeof ({call}_PARAMS)"),
        ));
        exprs.push((format!("ioc_{call}"), call.to_string()));
    }
    exprs.push((
        "NVRM_PERFMON_UTIL_BUFFER_SIZE".into(),
        "NVRM_PERFMON_UTIL_BUFFER_SIZE".into(),
    ));
    let values = cc_values(&cc, &cflags, &wrapper, &exprs, &out);

    let mut abi = String::new();
    for (t, size) in ABI_TYPES.iter().zip(&values) {
        writeln!(abi, "unsafe impl Pod for {t} {{}}").unwrap();
        writeln!(
            abi,
            "const _: () = assert!(core::mem::size_of::<{t}>() == {size});"
        )
        .unwrap();
    }
    for ((ioc, nr, ty), value) in IOCTLS.iter().zip(&values[ABI_TYPES.len()..]) {
        writeln!(abi, "const _: () = assert!({ioc} as u32 as u64 == {value});").unwrap();
        // The checks nvidia_ioctl() and nv_validate_ioctl_data() make.
        writeln!(
            abi,
            "const _: () = assert!({ioc} as u32 >> 30 == 3 \
             && ({ioc} as u32 >> 8) & 0xff == NV_IOCTL_MAGIC as u32 \
             && {ioc} as u32 & 0xff == {nr} as u32 \
             && (({ioc} as u32 >> 16) & 0x3fff) as usize == core::mem::size_of::<{ty}>());"
        )
        .unwrap();
    }
    let uvm_values = &values[ABI_TYPES.len() + IOCTLS.len()..];
    for (call, value) in UVM_CALLS.iter().zip(uvm_values.chunks(2)) {
        let (size, request) = (value[0], value[1]);
        writeln!(
            abi,
            "unsafe impl Pod for {call}_PARAMS {{}}\n\
             const _: () = assert!(core::mem::size_of::<{call}_PARAMS>() == {size});\n\
             const _: () = assert!(NVRM_UVM_IOC_{call} as u64 == {request});\n\
             impl UvmParams for {call}_PARAMS {{\n\
                 const REQUEST: u32 = NVRM_UVM_IOC_{call} as u32;\n\
                 const NAME: &'static str = \"{call}\";\n\
                 fn status(&self) -> u32 {{ self.rmStatus }}\n\
                 fn set_status(&mut self, status: u32) {{ self.rmStatus = status; }}\n\
             }}"
        )
        .unwrap();
    }
    writeln!(
        abi,
        "const _: () = assert!(NVRM_PERFMON_UTIL_BUFFER_SIZE as u64 == {});",
        values[values.len() - 1]
    )
    .unwrap();
    fs::write(out.join("abi.rs"), abi).unwrap();
}
