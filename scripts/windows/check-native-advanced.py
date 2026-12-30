#!/usr/bin/env python3
"""Verify native advanced edit readbacks and full RGB16 target-ICC integration."""
import argparse, hashlib, json, os, shutil, struct, subprocess, tempfile
from pathlib import Path
import numpy as np
import tifffile as tf

def sha(p):
    with p.open("rb") as f:
        return hashlib.file_digest(f,"sha256").hexdigest()

def read_rgb(p,icc):
    with p.open("rb") as f:
        magic,w,h,n=struct.unpack("<8sIII",f.read(20))
        assert magic==b"NFRGB16\0" and f.read(n)==icc
        return np.fromfile(f,"<u2").reshape(h,w,3)

def read_tif(p,icc):
    with tf.TiffFile(p) as f:
        page=f.pages[0]
        assert page.bitspersample==16 and bytes(page.tags[34675].value)==icc
        return page.asarray()

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ["lab","worker","rollback-worker","sample","portrait","nx","out"]:
        p.add_argument("--"+name,type=Path,required=True)
    a=p.parse_args()
    out=a.out.resolve();out.mkdir(parents=True,exist_ok=True)
    report=out/"integrated-advanced.json";assert not report.exists()
    env=os.environ.copy();env["NEFKON_EXTERNAL_RENDERER"]=str(a.worker.resolve())
    def run(args):
        return subprocess.run([str(x) for x in args],env=env,capture_output=True,timeout=180)
    adv={"native_pc_contrast":1.25,"native_pc_saturation":-0.75,"native_pc_brightness":0.5,
         "native_pc_hue":0.5,"native_pc_sharpness":5.5,"native_pc_clarity":1.25,"native_pc_mid_sharp":2.0}
    options="".join(f"{k.removeprefix('native_').replace('_','-')}={v}\n" for k,v in adv.items())
    cases=[
       ("standard-advanced",a.sample,{"native_picture":1,**adv},"picture=standard\n"+options,True),
       ("portrait-combined",a.portrait,{"native_wb":3,"native_kelvin":5200,"native_tint":2.0,"native_picture":1,**adv},"wb=daylight\nkelvin=5200\ntint=2.0\npicture=standard\n"+options,True),
       ("latest-mono",a.sample,{"native_process":1,"native_picture":10},"process=latest\npicture=flat-mono\n",True),
       ("latest-flex-base",a.sample,{"native_process":1,"native_picture":12},"process=latest\npicture=flexible\n",True),
       ("bad-step",a.sample,{"native_pc_contrast":0.1},"pc-contrast=0.1\n",False),
       ("mono-chroma",a.sample,{"native_picture":4,"native_pc_saturation":1.0},"picture=monochrome\npc-saturation=1.0\n",False),
       ("legacy-default",a.sample,{},"",True)]
    rows=[]
    with tf.TiffFile(a.nx) as f:
        icc=bytes(f.pages[0].tags[34675].value);nx=f.pages[0].asarray()
    with tempfile.TemporaryDirectory(prefix="NefKon-advanced-qa-") as tmp:
        t=Path(tmp);folder=t/"NefKon Edits";folder.mkdir()
        profile=t/"target.icc";profile.write_bytes(icc)
        for name,source,edits,request,supported in cases:
            raw=t/source.name;shutil.copyfile(source,raw);h=sha(source)
            recipe=folder/(raw.name+".toml")
            recipe.write_text("version = 2\n[edits]\n"+"".join(f"{k} = {v}\n" for k,v in edits.items()),encoding="utf-8")
            rh=sha(recipe);options=t/"opts.txt";options.write_text(request)
            direct=t/"worker.bin";dest=t/"render.tif"
            command=[a.worker.resolve(),"--nefkon-render-v2",raw,"0","0",profile,direct,options] if request else [a.rollback_worker.resolve(),"--nefkon-render-v1",raw,"0","0",profile,direct]
            q=run(command);k=run([a.lab.resolve(),"render-recipe-with","alternate",raw,dest,profile])
            row=dict(case=name,worker_code=q.returncode,strict_code=k.returncode,
                     readback=q.stderr.decode("utf-8","replace"),engine=k.stdout.decode("utf-8","replace"))
            if supported:
                assert q.returncode==k.returncode==0 and "local RGB16 worker" in row["engine"],row
                pixels=read_tif(dest,icc);direct_pixels=read_rgb(direct,icc)
                assert np.array_equal(pixels,direct_pixels)
                row.update(shape=pixels.shape,icc_exact=True,worker_pixels_equal=True)
                if name=="legacy-default":row["nx_mae"]=float(np.abs(nx.astype(np.int32)-pixels.astype(np.int32)).mean())
                elif source==a.sample:
                    row["delta_from_as_shot"]=float(np.abs(nx.astype(np.int32)-pixels.astype(np.int32)).mean())
                    assert row["delta_from_as_shot"]>10
                del pixels,direct_pixels;direct.unlink();dest.unlink()
            else:
                assert q.returncode and k.returncode and not direct.exists() and not dest.exists(),row
                aut=run([a.lab.resolve(),"render-recipe-with","auto",raw,dest,profile])
                assert aut.returncode==0 and "native controls approximated" in aut.stdout.decode("utf-8","replace")
                auto=read_tif(dest,icc);dest.unlink()
                rust=run([a.lab.resolve(),"render-recipe-with","rust",raw,dest,profile])
                assert rust.returncode==0 and np.array_equal(auto,read_tif(dest,icc))
                row.update(fallback_equal=True,label=aut.stdout.decode("utf-8","replace"));del auto;dest.unlink()
            assert sha(raw)==sha(source)==h and sha(recipe)==rh
            rows.append(row);report.write_text(json.dumps(rows,indent=2),encoding="utf-8");print(json.dumps(row),flush=True)
            recipe.unlink();raw.unlink()
    print("ALL_NATIVE_ADVANCED_FINISHED",len(rows),flush=True)

if __name__=="__main__":main()
