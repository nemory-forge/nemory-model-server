"""Use the installed Strata fit model for Nemory's Qwen4 preview and auto context."""
import ctypes
import json
import os
from pathlib import Path
import subprocess
import sys

control, config, raw_settings = sys.argv[1:]
sys.path.insert(0, control)
from strata_control import drafting as draft_fit, qwen4_family, qwen4_fit as fit


class PhysicalMemory(ctypes.Structure):
    _fields_ = [("length", ctypes.c_uint32), ("load", ctypes.c_uint32)] + [
        (name, ctypes.c_uint64)
        for name in ("total", "free", "total_page", "free_page", "virtual", "free_virtual", "extended")
    ]


with open(config, encoding="utf-8-sig") as file:
    source = json.load(file)
settings = json.loads(raw_settings)
options = {key: value for key, value in (settings.get("options") or {}).items() if value is not None}
server = {key: value for key, value in (settings.get("server") or {}).items() if value is not None}
binding = source.get("nmsBinding") or {}
if binding.get("family") != qwen4_family.FAMILY or source.get("arch") != "qwen4exp_q4_lite":
    raise SystemExit("No Qwen4 fit data")
build = binding.get("build") or qwen4_family.build_of_config(source)
if build not in fit.BUILD_BYTES and build not in qwen4_family.GGUF_BUILDS:
    raise SystemExit("No Qwen4 fit data")
native = build in fit.BUILD_BYTES

args = (source.get("args") or []) + (source.get("user_args") or [])


def flag(*names):
    for index in range(len(args) - 1, -1, -1):
        key, equals, setting = str(args[index]).partition("=")
        if key in names:
            return setting if equals else next(iter(args[index + 1:index + 2]), None)
    return None


memory = PhysicalMemory()
memory.length = ctypes.sizeof(memory)
if not ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(memory)):
    raise SystemExit("No RAM telemetry")
smi = Path(os.environ.get("SystemRoot", r"C:\Windows")) / "System32" / "nvidia-smi.exe"
report = subprocess.check_output(
    [str(smi), "-i", "0", "--query-gpu=memory.free,memory.total", "--format=csv,noheader,nounits"],
    text=True, timeout=5, creationflags=subprocess.CREATE_NO_WINDOW,
)
free_vram, total_vram = [int(value) for value in report.strip().split(",")]
mode = server.get("resource_profile")
vision = settings.get("vision")
vision_block = source.get("vision") or {}
has_vision = vision != "off" and bool(vision_block or flag("--vision") or "--vision" in args)
vision_gpu = has_vision and (vision == "gpu" or (vision != "cpu" and (
    bool(vision_block.get("gpu")) if not native else flag("--vision-device") != "cpu"
)))
default_vram = (2048 if vision_gpu else (1024 if total_vram > 16384 else 1536))
if mode == "work" and total_vram > 16384:
    default_vram = max(default_vram, total_vram // 5)
manual_vram = options.get("vram-reserve-mib", options.get("vram-reserve"))
vram_reserve = float(manual_vram if manual_vram is not None else (
    default_vram if mode else (flag("--vram-reserve-mib", "--vram-reserve") or default_vram)
)) / 1024
manual_ram = options.get("ram-reserve-mib")
ram_env = (settings.get("env") or {}).get("STRATA_RAM_KEEP_GIB")
if ram_env is None:
    ram_env = (source.get("env") or {}).get("STRATA_RAM_KEEP_GIB")
ram_reserve = float(manual_ram) / 1024 if manual_ram is not None else (
    float(ram_env) if ram_env and not native else (
        2 if mode == "performance" else memory.total / fit.GIB / 5 if mode == "work" else
        float(flag("--ram-reserve-mib") or 6144) / 1024
    )
)
vram = max(0, free_vram / 1024 - max(0, vram_reserve))
ram = max(0, memory.free / fit.GIB - max(0, ram_reserve))
kv = options.get("kv") or flag("--kv") or qwen4_family.kv_default(build)
drafting = server.get("drafting", source.get("drafting"))
mtp = drafting not in ("off", "dflash2") and bool(source.get("qwen4_mtp") or flag("--mtp"))
loop = drafting != "dflash2" and server.get("loop", bool(source.get("qwen4_loop")))
parallel = 1 if drafting == "dflash2" else int(settings.get("parallel") or source.get("parallel") or 1)
ple_path = flag("--ple-gguf", "--engram")
ple = Path(ple_path).stat().st_size / fit.GIB if ple_path else 0


def estimate(context):
    if native:
        need = fit.vram_need_gib(build, context, vision_gpu, mtp, loop, kv)
    else:
        need, _, _ = fit.gguf_plan(vram, ram, ctx=context, mtp=mtp, loop=loop, kv=kv, build=build)
        if vision_gpu:
            need += fit.VISION_GPU_GIB
    need += fit.kv_gib(context, parallel - 1, kv) if parallel > 1 else 0
    if drafting == "dflash2":
        need += draft_fit.qwen4_vram_gb(strata_tier=native) / fit.GIB_TO_GB
    # Discrete CUDA reads the PLE table through a file mapping. Its full
    # on-disk size is not a committed RAM allocation.
    ram_need = max(0, need - vram)
    if has_vision and not vision_gpu:
        ram_need += fit.VISION_GPU_GIB
    return need, ram_need


automatic = server.get("automatic_context") is True
maximum = fit.max_context_for(build)
target = int(settings.get("context") or (maximum if automatic else flag("--max-context", "--max-ctx") or fit.DEFAULT_CONTEXT))
if automatic:
    choices = sorted((size for size in {4096, 16384, *fit.contexts_for(build)}
                      if size <= min(target, maximum)), reverse=True)
    if not choices:
        choices = [min(target, maximum)]
    target = next((size for size in choices if estimate(size)[1] <= ram), choices[-1])
need_vram, need_ram = estimate(target)
print(json.dumps({
    "context": target, "vramGiB": round(min(need_vram, vram), 2), "ramGiB": round(need_ram, 2),
    "freeVramGiB": round(free_vram / 1024, 2), "freeRamGiB": round(memory.free / fit.GIB, 2),
    "ssd": need_ram > ram, "pleGiB": round(ple, 2), "aboveRuntimeLimit": target > maximum,
}))
