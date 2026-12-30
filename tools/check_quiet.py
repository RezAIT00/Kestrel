"""Windows smoke test for the low CPU launcher. No workload or benchmarks."""
import ctypes
from ctypes import wintypes
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def inspect_worker():
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    handle = wintypes.HANDLE
    kernel.GetCurrentProcess.restype = handle
    kernel.OpenJobObjectW.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.LPCWSTR]
    kernel.OpenJobObjectW.restype = handle
    process = handle(kernel.GetCurrentProcess())
    job = handle(kernel.OpenJobObjectW(4, False, os.environ["KESTREL_CPU_JOB"]))
    assert job.value, ctypes.get_last_error()
    try:
        member = wintypes.BOOL()
        assert kernel.IsProcessInJob(process, job, ctypes.byref(member)) and member.value
        rate = (wintypes.DWORD * 2)()
        assert kernel.QueryInformationJobObject(job, 15, ctypes.byref(rate), 8, None)
        assert list(rate) == [5, 200], list(rate)
        mask, system = ctypes.c_size_t(), ctypes.c_size_t()
        assert kernel.GetProcessAffinityMask(process, ctypes.byref(mask), ctypes.byref(system))
        assert mask.value.bit_count() == 1
        assert kernel.GetPriorityClass(process) == 0x4000
        for name in ("CARGO_BUILD_JOBS", "RUST_TEST_THREADS", "RAYON_NUM_THREADS",
                     "KESTREL_QUIET_BUILD", "OMP_NUM_THREADS", "OPENBLAS_NUM_THREADS", "MKL_NUM_THREADS"):
            assert os.environ[name] == "1", name
        assert sys.argv[2:] == ["with spaces", "--flag", "light & shadow", "α"], sys.argv
    finally:
        kernel.CloseHandle(job)


def main():
    if os.name != "nt":
        print("SKIP Windows job test")
        return
    if len(sys.argv) > 1 and sys.argv[1] == "--worker":
        inspect_worker()
        sys.exit(17)  # The wrapper must retain the program's exit status.
    script = Path(__file__).resolve()
    with tempfile.TemporaryDirectory(prefix="Kestrel quiet ") as cwd:
        command = ["powershell.exe", "-NoProfile", "-NonInteractive", "-File",
                   str(script.with_name("quiet.ps1")), sys.executable, str(script),
                   "--worker", "with spaces", "--flag", "light & shadow", "α"]
        result = subprocess.run(command, cwd=cwd, timeout=45, capture_output=True,
                                creationflags=subprocess.CREATE_NO_WINDOW)
        assert result.returncode == 17, (result.returncode, result.stderr, result.stdout)
    print("PASS child job, 2% hard cap, priority, CPU affinity, argument handling and exit status")


if __name__ == "__main__":
    main()
