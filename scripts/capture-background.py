"""Windows / pywin32. Capture only NefKon's own render on a separate desktop."""
import argparse
from pathlib import Path
import subprocess
import shutil
import tempfile
import uuid

import pywintypes
import win32api
import win32con
import win32event
import win32process
import win32service


def capture(exe, source, output, view, size, settings, check=None, menu=None, workshop=False, scale=100, ui='reference', fit=False, adjustments=None):
    # No desktop-switch access, screen readback, cursor movement or key injection.
    name = "NefKonCapture-" + uuid.uuid4().hex
    rights = (win32con.DESKTOP_CREATEWINDOW | win32con.DESKTOP_CREATEMENU |
              win32con.DESKTOP_READOBJECTS | win32con.DESKTOP_WRITEOBJECTS |
              win32con.DESKTOP_ENUMERATE)
    desktop = win32service.CreateDesktop(name, 0, rights, None)
    try:
        startup = win32process.STARTUPINFO()
        startup.lpDesktop = name
        flags = ["--capture-size=" + size, "--capture-exit", "--zoom-percent=10.5",
                 "--capture-ui", str(output)]
        if fit:
            flags.remove("--zoom-percent=10.5")
        if menu:
            flags.append("--capture-menu")
        if workshop:
            flags.append("--workshop-menus")
        flags.append("--ui-scale=" + str(scale))
        if adjustments:
            flags.append("--adjustments=" + adjustments)
        if check:
            flags = ["--restore-multi-layout"] if check == "restore" else []
        command = subprocess.list2cmdline([
            str(exe), *(["--ui=" + ui] if ui != "default" else []), "--view=" + view, *flags,
            "--settings-dir", settings, str(source),
        ])
        proc, thread, pid, _ = win32process.CreateProcess(
            str(exe), command, None, None, False, subprocess.BELOW_NORMAL_PRIORITY_CLASS,
            None, str(exe.parent), startup,
        )
        try:
            verified = False
            for _ in range(150):
                if win32event.WaitForSingleObject(proc, 50) == win32event.WAIT_OBJECT_0:
                    break
                try:
                    windows = desktop.EnumDesktopWindows()
                    verified = any(win32process.GetWindowThreadProcessId(h)[1] == pid for h in windows)
                except pywintypes.error as error:
                    if error.winerror not in (0, 1400):
                        raise
                if verified:
                    break
            if not verified:
                raise RuntimeError("No NefKon window on the isolated desktop")
            print("Verified NefKon PID", pid, "on", name)
            if menu:
                run_ui_test(startup, pid, output, "menu", menu)
            if check:
                run_ui_test(startup, pid, output, check)
                if win32event.WaitForSingleObject(proc, 12000) != win32event.WAIT_OBJECT_0:
                    raise TimeoutError("Test app did not close")
                if win32process.GetExitCodeProcess(proc):
                    raise RuntimeError("Test app exited with an error")
                return
            if win32event.WaitForSingleObject(proc, 60000) != win32event.WAIT_OBJECT_0:
                raise TimeoutError("Timed out waiting for NefKon's own render")
            if win32process.GetExitCodeProcess(proc) or not output.is_file():
                raise RuntimeError("Background capture failed")
            with output.open("rb") as image:
                if image.read(8) != b"\x89PNG\r\n\x1a\n":
                    raise RuntimeError("Invalid PNG")
            print(f"{view} {size} -> {output}")
        finally:
            if win32process.GetExitCodeProcess(proc) == win32con.STILL_ACTIVE:
                win32api.TerminateProcess(proc, 1)
                win32event.WaitForSingleObject(proc, 5000)
            thread.Close()
            proc.Close()
    finally:
        desktop.CloseDesktop()


def run_ui_test(startup, pid, output, check, menu=None):
    shell = shutil.which("pwsh")
    if menu:
        script = Path(__file__).with_name("open-background-menu.ps1").resolve()
        options = ["-Menu", menu, "-Log", str(output.with_suffix(".log"))]
    elif check == "gallery":
        script = Path(__file__).with_name("check-gallery-navigation.ps1").resolve()
        options = ["-WorkRoot", str(output), "-ReuseFixture"]
    else:
        script = Path(__file__).with_name("check-background-panels.ps1").resolve()
        options = ["-OutputDir", str(output), "-Phase", check]
    command = subprocess.list2cmdline([
        shell, "-NoProfile", "-NonInteractive", "-File", str(script),
        "-TrialId", str(pid), *options,
    ])
    helper, thread, _, _ = win32process.CreateProcess(
        shell, command, None, None, False, subprocess.CREATE_NO_WINDOW | subprocess.BELOW_NORMAL_PRIORITY_CLASS,
        None, str(script.parent), startup,
    )
    try:
        if win32event.WaitForSingleObject(helper, 155000) != win32event.WAIT_OBJECT_0:
            win32api.TerminateProcess(helper, 1)
            raise TimeoutError("UI check exceeded its deadline")
        if win32process.GetExitCodeProcess(helper):
            raise RuntimeError(f"UI test failed, see {output}")
    finally:
        thread.Close()
        helper.Close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    checks = parser.add_mutually_exclusive_group()
    checks.add_argument("--check-folders", action="store_true")
    checks.add_argument("--check-panels", action="store_true")
    checks.add_argument("--check-gallery", action="store_true")
    checks.add_argument("--menu", choices=["file", "edit", "browser", "image", "adjust", "view", "window", "help", "tools", "zoom"])
    parser.add_argument("--workshop-menus", action="store_true")
    parser.add_argument("--ui", choices=["classic","studio","reference","default"], default="default")
    parser.add_argument("--adjustments", choices=["workshop","lightroom"])
    parser.add_argument("--fit",action="store_true")
    parser.add_argument("--scale", type=int, choices=[80,100,125,150,175], default=100)
    parser.add_argument("source", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--view", choices=["single", "grid", "list", "two", "four", "before"], default="single")
    parser.add_argument("--size", choices=["2048x1097", "1280x800", "1600x900"], default="2048x1097")
    args = parser.parse_args()
    program = Path(__file__).resolve().parents[1] / "target/release/nefkon.exe"
    if args.check_gallery:
        args.output.mkdir(parents=True, exist_ok=False)
        photos = args.output.resolve() / "jpeg-1000"
        photos.mkdir()
        for i in range(1, 1001):
            filename = f"photo-{i:05}.jpg"
            shutil.copyfile(args.source / filename, photos / filename)
        (photos / "photo-00002-broken.jpg").write_bytes(b"deliberately truncated test file")
        capture(program, photos, args.output.resolve(), "grid", args.size,
                str(args.output.resolve() / "settings"), "gallery", ui=args.ui)
        raise SystemExit(0)
    if args.check_folders:
        args.output.mkdir(parents=True, exist_ok=False)
        with tempfile.TemporaryDirectory(prefix="NefKonFolders-") as temp:
            photos = Path(temp) / "photos"
            album = photos / "选片测试"
            album.mkdir(parents=True)
            shutil.copyfile(args.source / "DSC_4301.NEF", photos / "DSC_4301.NEF")
            shutil.copyfile(args.source / "DSC_4345.NEF", album / "DSC_4345.NEF")
            for phase in ["folders","reopen"]:
                if phase == "reopen":
                    shutil.copyfile(args.source / "DSC_4345.NEF", photos / "DSC_4345.NEF")
                capture(program, photos, args.output.resolve(), "single", args.size,
                        str(Path(temp) / "settings"), phase, ui="studio")
                if phase == "folders" and list(photos.rglob("NefKon Edits")):
                    raise RuntimeError("Layout changes wrote unexpected edit records")
            if not (photos / "NefKon Edits" / "DSC_4301.NEF.toml").exists():
                raise RuntimeError("Exposure adjustment did not save")
            if (photos / "DSC_4301.NEF").read_bytes() != (args.source / "DSC_4301.NEF").read_bytes():
                raise RuntimeError("Original photo was modified")
        raise SystemExit(0)
    if args.check_panels:
        args.output.mkdir(parents=True, exist_ok=False)
        with tempfile.TemporaryDirectory(prefix="NefKonPanels-") as temp:
            photos = Path(temp) / "photos"
            photos.mkdir()
            for file in ["DSC_4301.NEF", "DSC_4333.NEF", "DSC_4335.NEF", "DSC_4345.NEF"]:
                shutil.copyfile(args.source / file, photos / file)
            for phase in ["arrange", "restore"]:
                capture(program, photos, args.output.resolve(), "single", args.size,
                        str(Path(temp) / "settings"), phase, ui=args.ui)
            if (photos / "NefKon Edits").exists():
                raise RuntimeError("Navigation wrote unexpected edit records")
        raise SystemExit(0)
    if args.output.exists() or args.output.suffix.lower() != ".png":
        parser.error("Specify a new .png file")
    if not args.source.exists():
        parser.error("Photo or directory not found")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="NefKonCapture-") as temp:
        capture(program, args.source.resolve(), args.output.resolve(), args.view, args.size, temp,
                menu=args.menu, workshop=args.workshop_menus, scale=args.scale, ui=args.ui, fit=args.fit, adjustments=args.adjustments)
