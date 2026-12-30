#!/usr/bin/env python3
"""Full-resolution native control/recipe roundtrip, with explicit fallback."""
import argparse, hashlib, json, os, shutil, struct, subprocess, tempfile
from pathlib import Path
import numpy as np
import tifffile as tf

def digest(p):
    with p.open("rb") as f:return hashlib.file_digest(f,"sha256").hexdigest()

def run(args,env):
    return subprocess.run([str(x) for x in args],env=env,capture_output=True,timeout=150)

def tif(p,profile):
    with tf.TiffFile(p) as f:
        v=f.pages[0];assert bytes(v.tags[34675].value)==profile and v.bitspersample==16
        return v.asarray()

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ("lab","worker","sample","old-sample","reference","out"):
        parser.add_argument("--"+name,type=Path,required=True)
    a=parser.parse_args();lab=a.lab.resolve();worker=a.worker.resolve()
    out=a.out.resolve();out.mkdir(parents=True,exist_ok=True);report=out/"native-integrated-matrix.json"
    assert not report.exists()
    env=os.environ.copy();env["NEFKON_EXTERNAL_RENDERER"]=str(worker)
    rows=[]
    with tempfile.TemporaryDirectory(prefix="NefKon-native-qa-") as tmp:
        t=Path(tmp);folder=t/"NefKon Edits";folder.mkdir()
        pairs=[("native-vivid-zero",a.sample,0,{"native_picture":3},"picture=vivid\n",True),
               ("native-vivid-plus",a.sample,1,{"native_picture":3},"picture=vivid\n",True),
               ("native-wb",a.sample,0,{"native_wb":1,"native_kelvin":6500},"wb=auto\nkelvin=6500\n",True),
               ("native-adl",a.sample,0,{"native_adl":4},"adl=high\n",True),
               ("native-combined",a.sample,0,{"native_wb":3,"native_picture":3,"native_adl":4},
                "wb=daylight\nkelvin=0\npicture=vivid\nadl=high\n",True),
               ("older-flat-unsupported",a.old_sample,0,{"native_picture":7},"picture=flat\n",False),
               ("WB-out-of-range",a.sample,0,{"native_wb":3,"native_kelvin":10000},"wb=daylight\nkelvin=10000\n",False)]
        for name,original,ev,params,request,supported in pairs:
            raw=t/original.name;shutil.copyfile(original,raw);h=digest(original)
            recipe=folder/(raw.name+".toml");recipe.write_text(f"version = 2\n[edits]\nev = {float(ev)}\n"+"".join(f"{k} = {v}\n" for k,v in params.items()),encoding="utf-8");rh=digest(recipe)
            ref=a.reference/f"VI-{ev}"/(a.sample.stem+".TIF")
            with tf.TiffFile(ref) as f:p=f.pages[0];profile=bytes(p.tags[34675].value);nx=p.asarray()
            icc=t/"profile.icc";icc.write_bytes(profile)
            options=t/"options.txt";options.write_text(request)
            direct=t/"worker.rgb16"
            q=run([worker,"--nefkon-render-v2",raw,ev,0,icc,direct,options],env)
            dest=t/"out.tif"
            k=run([lab,"render-recipe-with","alternate",raw,dest,icc],env)
            row=dict(case=name,strict_exit=k.returncode,worker_exit=q.returncode,
                worker_readback=q.stderr.decode("utf-8","replace"),strict_output=dest.exists(),
                engine=k.stdout.decode("utf-8","replace"),source_unchanged=digest(raw)==digest(original)==h,
                recipe_unchanged=digest(recipe)==rh)
            assert row["source_unchanged"] and row["recipe_unchanged"]
            if supported:
                assert q.returncode==k.returncode==0 and direct.exists() and dest.exists() and "local RGB16 worker" in row["engine"]
                with direct.open("rb") as f:
                    magic,w,he,n=struct.unpack("<8sIII",f.read(20));assert magic==b"NFRGB16\0" and f.read(n)==profile
                    worker_pixels=np.fromfile(f,dtype="<u2").reshape(he,w,3)
                pixels=tif(dest,profile)
                assert np.array_equal(pixels,worker_pixels)
                row.update(width=w,height=he,icc_exact=True,worker_pixels_equal=True)
                if name.startswith("native-vivid"):
                    row["nx_vivid_mae"]=float(np.abs(pixels.astype(np.int32)-nx.astype(np.int32)).mean())
                direct.unlink();dest.unlink()
            else:
                assert q.returncode and k.returncode and not direct.exists() and not dest.exists()
                k=run([lab,"render-recipe-with","auto",raw,dest,icc],env)
                assert k.returncode==0 and dest.exists()
                pixels=tif(dest,profile);dest.unlink()
                f=run([lab,"render-recipe-with","rust",raw,dest,icc],env)
                assert f.returncode==0 and np.array_equal(pixels,tif(dest,profile))
                label=k.stdout.decode("utf-8","replace")
                assert "native controls approximated" in label
                row.update(fallback_pixel_equal=True,fallback_label=label)
                dest.unlink()
            assert digest(recipe)==rh and digest(raw)==digest(original)==h
            rows.append(row);report.write_text(json.dumps(rows,ensure_ascii=False,indent=2),encoding="utf-8");print(json.dumps(row,ensure_ascii=False),flush=True)
            recipe.unlink();raw.unlink()
    print("ALL_NATIVE_CONTROLS_FINISHED",len(rows),flush=True)

if __name__=="__main__":main()
