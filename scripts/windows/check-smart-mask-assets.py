"""Isolated r37 verifier; Python 3.11+, never modifies the source or GUI handoff.
Usage:
  python check-smart-mask-assets.py --lab PATH/nefkon-lab.exe --photo PATH/DSC.NEF
     [--handoff-photo PATH/copied/DSC.NEF] [--wrong-photo PATH/OTHER.NEF]
     [--expect-portrait] [--work-root PATH] [--icc PATH/sRGB.icm]

App must have saved at least one visible, nonzero adjustment on an AI raster
mask. For a real product handoff, use File > Import Photos > preserve NefKon
edits/versions first, then pass the actual destination. With no handoff input
this script tests portable byte-copy/reopen only, NOT the GUI copy feature.
Requires numpy/tifffile+imagecodecs or OpenCV for full RGB16 geometry comparison;
Pillow alone verifies geometry at RGB8 (explicitly labelled).
"""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import tempfile
import tomllib


def fail(message):
    raise RuntimeError(message)


def sha(path):
    h = hashlib.sha256()
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1024 * 1024), b""):
            h.update(block)
    return h.hexdigest()


def regular(path):
    # Reject symlinks and Windows reparse points; no recursion outside fixtures.
    st = path.lstat()
    if path.is_symlink() or getattr(st, "st_file_attributes", 0) & 0x400 or not path.is_file():
        fail(f"not a regular fixture file: {path}")
    return path


def directory(path):
    st = path.lstat()
    if path.is_symlink() or getattr(st, "st_file_attributes", 0) & 0x400 or not path.is_dir():
        fail(f"not a regular fixture directory: {path}")
    return path


def family(photo):
    """One exact filename + associated independent photo records, not other photos."""
    directory(photo.parent)
    files = {photo.name: regular(photo)}
    for folder, suffix, nested in (
        ("NefKon Edits", ".toml", False),
        ("NefKon Metadata", ".xmp", False),
        ("NefKon Versions", "", True),
        ("NefKon Masks", "", True),
    ):
        root = photo.parent / folder
        if not root.exists():
            continue
        directory(root)
        member = root / (photo.name + suffix)
        if not member.exists():
            continue
        if not nested:
            files[f"{folder}/{member.name}"] = regular(member)
            continue
        directory(member)
        for child in member.iterdir():
            if child.name.endswith(".lock"):
                continue
            files[f"{folder}/{member.name}/{child.name}"] = regular(child)
    return files


def fingerprint(files):
    return {path: sha(file) for path, file in files.items()}


def copy_family(photo, out):
    out.mkdir()
    for rel, original in family(photo).items():
        dest = out / rel
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(original, dest)
    return out / photo.name


def recipe(photo):
    return photo.parent / "NefKon Edits" / (photo.name + ".toml")


def refs(path):
    doc = tomllib.loads(regular(path).read_text(encoding="utf-8"))
    edits = doc["edits"]
    stack = edits.get("masks", {})
    components = stack.get("components", [])[:stack.get("count", 0)]
    layers = stack.get("layers", [])
    mask_ids = []
    visibly_adjusted = False
    for c in components:
        s = c.get("shape", {})
        if s.get("kind") != "raster":
            continue
        asset = bytes(s["content_sha256"]).hex()
        mask_ids.append(asset)
        layer = layers[c["layer"]]
        visibly_adjusted |= (
            layer.get("active", False)
            and not layer.get("disabled", False)
            and any(float(v) != 0 for v in layer.get("adjustments", {}).values())
        )
    if not mask_ids:
        fail("recipe has no AI raster references")
    if not visibly_adjusted:
        fail("fixture needs an enabled, nonzero AI mask adjustment")
    if edits.get("ai_denoise", 0):
        fail("fixture must not require the separate AI denoise model")
    return edits, list(dict.fromkeys(mask_ids))


def inspect_asset(path, photo_hash):
    b = regular(path).read_bytes()
    if len(b) > 4 * 1024 * 1024 + 2048 or len(b) < 96:
        fail(f"invalid asset size: {path.name}")
    if hashlib.sha256(b).hexdigest() != path.stem or b[:8] != b"NKMSK001":
        fail(f"asset digest/magic invalid: {path.name}")
    if b[8:40].hex() != photo_hash:
        fail(f"asset original binding mismatch: {path.name}")
    full_w, full_h, w, h = struct.unpack_from("<4I", b, 72)
    p = 88
    strings = []
    for _ in range(4):
        n = struct.unpack_from("<H", b, p)[0]
        p += 2
        if not 0 < n <= 256 or p+n > len(b):
            fail("invalid asset descriptor")
        strings.append(b[p:p+n].decode("utf-8"))
        p += n
    alpha = b[p:]
    if not (0 < w <= 2048 and 0 < h <= 2048 and len(alpha) == w*h and any(alpha)):
        fail("invalid asset alpha dimensions/content")
    return dict(source_dimensions=[full_w, full_h], alpha_dimensions=[w,h],
                model_sha256=b[40:72].hex(), model=strings[0], label=strings[2],
                alpha_sha256=hashlib.sha256(alpha).hexdigest())


def patch_geometry(text, turns, crop):
    # Modify ONLY root [edits] geometry in a copied recipe. Keep every raster
    # reference and nested adjustment table byte-for-byte.
    match = re.search(r"(?m)^\[edits\]\s*$", text)
    if not match:
        fail("missing [edits] table in saved recipe")
    start = text.index("\n", match.start()) + 1
    after = re.search(r"(?m)^\s*\[\[?[^\n]+\]\]?\s*$", text[start:])
    end = start + after.start() if after else len(text)
    body = text[start:end]
    body = re.sub(r"(?m)^\s*turns\s*=\s*\d+[^\n]*\n?", "", body)
    body = re.sub(r"(?ms)^\s*crop\s*=\s*\[[^\]]*\][^\n]*\n?", "", body)
    body = f"turns = {turns}\ncrop = [{', '.join(str(x) for x in crop)}]\n" + body
    result = text[:start] + body + text[end:]
    parsed = tomllib.loads(result)["edits"]
    if parsed.get("turns") != turns or parsed.get("crop") != list(crop):
        fail("geometry patch failed")
    return result


def omit_masks(text):
    # Current TOML serializer uses separate dotted mask tables. Do not silently
    # strip unrelated fields or accept unknown recipe serialization.
    blocks = re.split(r"(?m)(?=^\[\[?[^\n]+\]\]?\s*$)", text)
    result = "".join(block for block in blocks
                     if not re.match(r"^\[\[?edits\.masks(?:\.|\])", block))
    if "masks" in tomllib.loads(result)["edits"]:
        fail("unexpected inline masks serialization; cannot isolate mask contribution")
    return result


def decode_pixels(path):
    """Return full RGB16 if installed codec supports LZW; else exact RGB8 view."""
    try:
        import tifffile
        arr = tifffile.imread(path)
        if arr.dtype.name == "uint16" and arr.ndim == 3 and arr.shape[2] == 3:
            return arr, "RGB16/tifffile"
    except (ImportError, ValueError, NotImplementedError, RuntimeError):
        pass
    try:
        import cv2
        arr = cv2.imread(str(path), cv2.IMREAD_UNCHANGED)
        if arr is not None and arr.dtype.name == "uint16" and arr.ndim == 3 and arr.shape[2] == 3:
            return arr[:, :, ::-1], "RGB16/OpenCV"
    except (ImportError, RuntimeError):
        pass
    from PIL import Image
    with Image.open(path) as im:
        if im.mode != "RGB":
            fail(f"unexpected rendered TIFF mode {im.mode}")
        return im.copy(), "RGB8/Pillow view"


def geometry_compare(base, transformed, crop):
    a, method = decode_pixels(base)
    b, method_b = decode_pixels(transformed)
    if method != method_b:
        fail("TIFF comparison codec changed")
    if method.startswith("RGB16"):
        import numpy as np
        rot = np.rot90(a, k=-1)
        h,w = rot.shape[:2]
        left,top,right,bottom = (math.floor(np.float32(n) * np.float32(f)) for n,f in zip((w,h,w,h),crop))
        expect = rot[top:h-bottom, left:w-right]
        if expect.shape != b.shape or not np.array_equal(expect,b):
            fail("geometry RGB16 pixels differ from oriented/cropped reference")
        return dict(method=method, source=[int(a.shape[1]),int(a.shape[0])], output=[int(b.shape[1]),int(b.shape[0])], exact=True)
    from PIL import Image, ImageChops
    rot = a.transpose(Image.Transpose.ROTATE_270)
    w,h = rot.size
    # Binary-exact crop fractions below (1/8,1/4) and normal photo dimensions.
    left,top,right,bottom = (math.floor(n*f) for n,f in zip((w,h,w,h),crop))
    expect = rot.crop((left,top,w-right,h-bottom))
    if expect.size != b.size or ImageChops.difference(expect,b).getbbox():
        fail("geometry RGB8 view differs from oriented/cropped reference")
    return dict(method=method,source=list(a.size),output=list(b.size),exact=True)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--lab", type=Path, required=True)
    p.add_argument("--photo", type=Path, required=True)
    p.add_argument("--handoff-photo", type=Path)
    p.add_argument("--wrong-photo", type=Path)
    p.add_argument("--expect-portrait", action="store_true")
    p.add_argument("--work-root", type=Path)
    p.add_argument("--icc", type=Path)
    args = p.parse_args()
    lab = regular(args.lab.absolute())
    photo = regular(args.photo.absolute())
    source_files = family(photo)
    original = fingerprint(source_files)
    edits, mask_ids = refs(recipe(photo))
    source_hash = original[photo.name]
    metas = [inspect_asset(photo.parent/"NefKon Masks"/photo.name/(m+".nkmask"),source_hash)
             for m in mask_ids]
    if len({tuple(m["source_dimensions"]) for m in metas}) != 1:
        fail("original dimensions disagree between selected assets")
    Path(args.work_root).mkdir(parents=True, exist_ok=True)
    run = Path(tempfile.mkdtemp(prefix="NefKon-smart-mask-assets-", dir=args.work_root))
    print("Evidence directory:",run,flush=True)
    log = run/"result.json"
    result = {"source_sha256":source_hash,"assets":metas,"checks":{},"evidence":str(run)}
    # No model or AI Python can resolve from this process. Retained copied assets
    # should render directly. Remove inherited external-provider override as well.
    env = {k:v for k,v in os.environ.items() if not k.startswith("NEFKON_AI_") and not k.startswith("NEFKON_SMART_MASK_") and k!="NEFKON_EXTERNAL_RENDERER"}
    env["NEFKON_AI_CONFIG"]=str(run/"nonexistent-runtime.toml")
    env["NEFKON_AI_PYTHON"]=str(run/"nonexistent-python.exe")
    env["NEFKON_SMART_MASK_MODEL"]=str(run/"nonexistent-model.onnx")
    icc = regular(args.icc.absolute()) if args.icc else None
    handoff_files = None
    handoff_hashes = None

    def invoke(name, argv, success):
        proc = subprocess.run([str(lab),*map(str,argv)],env=env,cwd=run,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,timeout=180)
        output = run/(name+".log")
        output.write_bytes(proc.stdout)
        if (proc.returncode==0)!=success:
            fail(f"{name}: unexpected exit {proc.returncode}; {output}")
        return proc.stdout.decode("utf-8",errors="replace")

    def render(name, target, success=True):
        output=run/(name+".tif")
        argv=["render-recipe",target,output]+([icc] if icc else [])
        message=invoke(name,argv,success)
        if success:
            if not output.is_file() or output.stat().st_size==0:
                fail(f"{name}: no output")
            return output
        if output.exists():
            fail(f"{name}: partial invalid output was published")
        if "mask" not in message.lower():
            fail(f"{name}: error did not identify mask asset: {message}")
        return None

    try:
        copied=copy_family(photo,run/"baseline")
        if fingerprint(family(copied))!=original:
            fail("isolated copy changed files")
        baseline=render("baseline-model-free",copied)
        result["checks"]["model_free_reopen"]={"sha256":sha(baseline)}
        if args.handoff_photo:
            other=regular(args.handoff_photo.absolute())
            if other.parent==photo.parent or other.name!=photo.name:
                fail("handoff must be in a different directory with the same original filename")
            handoff_files=family(other)
            handoff_hashes=fingerprint(handoff_files)
            if handoff_hashes!=original:
                fail("GUI handoff does not preserve exact original/recipe/versions/asset bytes")
            transfer=copy_family(other,run/"handoff-copy")
            mode="externally supplied GUI handoff validated"
        else:
            transfer=copy_family(copied,run/"handoff-copy")
            mode="portable byte copy only; product import NOT exercised"
        transferred=render("handoff-model-free",transfer)
        if sha(baseline)!=sha(transferred):
            fail("same-source handoff render is not byte deterministic")
        result["checks"]["handoff"]={"status":mode,"records":len(original),"sha256":sha(transferred)}
        # Negatives use isolated copies exclusively; this fixture is restored
        # between cases so each failure has precisely one injected cause.
        negative=copy_family(copied,run/"negative")
        asset=negative.parent/"NefKon Masks"/negative.name/(mask_ids[0]+".nkmask")
        payload=asset.read_bytes()
        asset.unlink()
        render("negative-missing",negative,False)
        asset.write_bytes(payload)
        tampered=bytearray(payload);tampered[-1]^=1
        asset.write_bytes(tampered)
        render("negative-tampered",negative,False)
        asset.write_bytes(payload)
        if args.wrong_photo:
            wrong=regular(args.wrong_photo.absolute())
            if wrong.suffix.lower()!=negative.suffix.lower() or sha(wrong)==source_hash:
                fail("wrong-photo must have same format and different bytes")
            shutil.copyfile(wrong,negative)
            wrong_mode="different supplied photo bytes under same filename"
        else:
            with negative.open("ab") as f:f.write(b"\0NefKon isolated source-binding test\0")
            wrong_mode="original copy SHA changed by appended sentinel (not a second photo)"
        render("negative-source",negative,False)
        result["checks"]["fail_closed"]={"missing":True,"tampered":True,"different_source":wrong_mode}
        work=copy_family(copied,run/"geometry")
        doc=recipe(work).read_text(encoding="utf-8")
        # Other geometrical resampling could change rotated reference; the test
        # intentionally isolates explicit 90-degree rotation and 1/8,1/4 crop.
        clean=patch_geometry(doc,0,[0.0]*4)
        current=tomllib.loads(clean)["edits"]
        if any(current.get(k,0) for k in ("straighten","distortion")) or any(current.get("perspective",[0,0])):
            fail("fixture must have straighten/perspective/distortion off for geometry equivalence")
        if current.get("camera_fit",{}).get("geometry",False):
            fail("fixture must have camera fit geometry off for geometry equivalence")
        if current.get("grain",0):
            fail("fixture must have grain off for deterministic comparison")
        recipe(work).write_text(clean,encoding="utf-8")
        before=render("geometry-full",work)
        crop=[0.125,0.25,0.125,0.125]
        recipe(work).write_text(patch_geometry(clean,1,crop),encoding="utf-8")
        after=render("geometry-rotated-cropped",work)
        geometry=geometry_compare(before,after,crop)
        if geometry["source"]!=metas[0]["source_dimensions"]:
            fail(f"asset source dimensions differ from rendered source: {geometry['source']}")
        focus=invoke("geometry-exif",["focus",work,"recipe"],True)
        match=re.search(r"orientation=(\d+)",focus)
        geometry["exif_orientation"]=int(match.group(1)) if match else None
        if args.expect_portrait and (geometry["source"][0]>=geometry["source"][1] or geometry["exif_orientation"] not in (5,6,7,8)):
            fail("portrait EXIF transform was not actually exercised")
        geometry["portrait_exif_required"]=args.expect_portrait
        result["checks"]["rotate_crop"]=geometry
        # Ensure actual mask adjusts rendered pixels, not merely its asset
        # being carried around. Other edits remain unchanged.
        recipe(work).write_text(omit_masks(clean),encoding="utf-8")
        unmasked=render("geometry-without-mask",work)
        if sha(before)==sha(unmasked):
            fail("enabled AI mask did not change exported image")
        result["checks"]["actual_mask_contribution"]={"masked_sha256":sha(before),"without_mask_sha256":sha(unmasked)}
        result["status"]="PASS"
    except Exception as e:
        result["status"]="FAIL"
        result["error"]=str(e)
        raise
    finally:
        try:
            if fingerprint(family(photo))!=original:
                fail("input photo family changed during test")
            if handoff_files is not None and fingerprint(family(args.handoff_photo.absolute()))!=handoff_hashes:
                fail("supplied GUI handoff changed during test")
            result["source_unchanged"]=True
        except Exception as e:
            result["status"]="FAIL"
            result["source_unchanged"]=False
            result["error"]=str(e)
            raise
        finally:
            log.write_text(json.dumps(result,ensure_ascii=False,indent=2),encoding="utf-8")
            print(json.dumps(result,ensure_ascii=False,indent=2),flush=True)


if __name__=="__main__":
    main()