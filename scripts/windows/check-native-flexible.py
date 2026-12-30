#!/usr/bin/env python3
"""Verify native flexible color full RGB16 target-ICC integration."""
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
    report=out/"integrated-flexible.json";assert not report.exists()
    env=os.environ.copy();env["NEFKON_EXTERNAL_RENDERER"]=str(a.worker.resolve())
    def run(args):
        return subprocess.run([str(x) for x in args],env=env,capture_output=True,timeout=180)
    mix=[15,20,-5,-10,21,4,35,-10,10,8,-12,8,20,-5,4,-9,23,-5,17,10,-18,11,6,-9]
    grade=[32,15,9,205,24,-7,310,12,8];shared=[65,-20];tone=[20,-15,25,10,-12,10]
    base={"native_process":1,"native_picture":12}
    def opt(d):
        return "".join(k.removeprefix("native_").replace("_","-")+"="+",".join(map(str,v))+"\n" for k,v in d.items())
    groups={"native_flex_mixer":mix,"native_flex_grading":grade,"native_flex_shared":shared,"native_flex_tone":tone}
    req="process=latest\npicture=flexible\n"
    cases=[
       ("flex-full",a.sample,{**base,**groups},req+opt(groups),True),
       ("flex-mixer",a.sample,{**base,"native_flex_mixer":mix},req+opt({"native_flex_mixer":mix}),True),
       ("flex-grading",a.sample,{**base,"native_flex_grading":grade,"native_flex_shared":shared},req+opt({"native_flex_grading":grade,"native_flex_shared":shared}),True),
       ("flex-tone-portrait",a.portrait,{**base,"native_flex_tone":tone},req+opt({"native_flex_tone":tone}),True),
       ("flex-incompatible-mode",a.sample,{"native_picture":1,"native_flex_mixer":mix},"picture=standard\n"+opt({"native_flex_mixer":mix}),False),
       ("legacy-flex-base",a.sample,base,req,True),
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
            command=[(a.rollback_worker if name=="legacy-flex-base" else a.worker).resolve(),"--nefkon-render-v2",raw,"0","0",profile,direct,options] if request else [a.rollback_worker.resolve(),"--nefkon-render-v1",raw,"0","0",profile,direct]
            q=run(command);k=run([a.lab.resolve(),"render-recipe-with","alternate",raw,dest,profile])
            row=dict(case=name,worker_code=q.returncode,strict_code=k.returncode,
                     readback=q.stderr.decode("utf-8","replace"),engine=k.stdout.decode("utf-8","replace"))
            if supported:
                assert q.returncode==k.returncode==0 and "local RGB16 worker" in row["engine"],row
                pixels=read_tif(dest,icc);direct_pixels=read_rgb(direct,icc)
                assert np.array_equal(pixels,direct_pixels)
                row.update(shape=pixels.shape,icc_exact=True,worker_pixels_equal=True,pixel_sha=hashlib.sha256(pixels.tobytes()).hexdigest())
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
    compare=[r["pixel_sha"] for r in rows if r["case"] in ("flex-full","flex-mixer","flex-grading","legacy-flex-base")]
    assert len(set(compare))==4
    print("ALL_NATIVE_FLEXIBLE_FINISHED",len(rows),flush=True)

if __name__=="__main__":main()
