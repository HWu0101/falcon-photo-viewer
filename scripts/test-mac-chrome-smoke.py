"""Run the packaged public host in a real native event loop before publishing a tester pack."""
import json
import os
import plistlib
from pathlib import Path
import shutil
import subprocess
import sys


# The title bar each bundle mode takes (falcon/native/src/mac_experiment.rs, `bar_for`): the normal app (no mode) and
# `control` take the bar inside the window, `candidate` the separate bar in Apple's title-bar slot. The probe modes show
# no toolbar of Falcon's, so their launch has nothing to pass. scripts/mac-launch-reports.json, written by a Rust test
# from the app's own report builder (`launch_report`), holds reports for every mode; test-mac-experiment-bundle.py runs
# each through this function.
BARS = {None: "window", "control": "window", "candidate": "separate"}


def validate_report(report, expected_build, mode):
    bar = BARS.get(mode)
    common = (bar is not None and report.get("bar") == bar
              and report.get("ready") is True and report.get("welcome") is False
              and report.get("association") is False and report.get("photo_width", 0) > 0
              and report.get("toolbar_roundtrip") is True and report.get("build") == expected_build)
    if bar == "window":
        # The main window mounted its bar, and the last pass over Apple's three window buttons placed them in it.
        own = (report.get("full_toolbar") is False and report.get("window_toolbar") is True
               and report.get("window_buttons") == "ok")
    else:
        own = (report.get("full_toolbar") is True
               # A toolbar taller than the title bar is drawn but cut off; "drew" is not "visible".
               and report.get("toolbar_clipped") is False
               and report.get("toolbar_mouse_down_can_move_window") is False
               and isinstance(report.get("titlebar_height"), (int, float)) and report["titlebar_height"] > 0)
    if not (common and own):
        raise RuntimeError(f"launch check failed (bundle mode {mode or 'none'}): {report}")


def main(executable, output):
    executable = Path(executable).resolve()
    info = plistlib.loads((executable.parent.parent / "Info.plist").read_bytes())
    expected_build = info.get("FalconBuildLabel", info.get("FalconSourceVersion"))
    if not expected_build:
        raise RuntimeError("packaged app has no expected build identity")
    mode = info.get("FalconExperimentMode")
    output = Path(output).resolve()
    output.mkdir(parents=True, exist_ok=True)
    report_path = output / "report.json"
    if report_path.exists():
        raise RuntimeError("use a fresh output directory; a stale report must not pass")
    env = dict(os.environ, FALCON_MAC_PROBE_SMOKE_OUT=str(report_path))
    try:
        with (output / "stdout.txt").open("w") as stdout, (output / "stderr.txt").open("w") as stderr:
            proc = subprocess.run([str(Path(executable).resolve())], env=env, stdout=stdout,
                                  stderr=stderr, timeout=45)
        if proc.returncode:
            raise RuntimeError(f"app exit status {proc.returncode}")
        validate_report(json.loads(report_path.read_text()), expected_build, mode)
    finally:
        # This run uses only the generated diagnostic grid/profile, never user photo data.
        profile = Path.home() / (f"Library/Application Support/Falcon Mac Full 04/{mode}/ci-smoke"
                                 if mode else "Library/Application Support/Falcon/ci-smoke")
        for log in profile.glob("falcon*.log"):
            shutil.copyfile(log, output / log.name)
    print(f"Packaged app ready (title bar: {BARS[mode]}); photo present; no onboarding/association dialog. "
          "Visual Gate A still required.")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
