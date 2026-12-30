#!/usr/bin/env python3
"""Validate actual native detail rendering, including stochastic film grain."""
import argparse, hashlib, json, os, shutil, struct, subprocess, tempfile, time
from pathlib import Path
import numpy as np
import tifffile as tf

def sha(p):
    with p.open("rb") as f:return hashlib.file_digest(f,"sha256").hexdigest()

def rgb(p,icc):
    with p.open("rb") as f:
        magic,w,h,n=struct.unpack("<8sIII",f.read(20))
        assert magic==b"NFRGB16\0" and f.read(n)==icc
        return np.fromfile(f,"<u2").reshape(h,w,3)

def tif(p,icc):
    with tf.TiffFile(p) as f:
        page=f.pages[0];assert page.bitspersample==16 and bytes(page.tags[34675].value)==icc
        return page.asarray()

def diff(a,b):
    # Chunk rows to avoid holding duplicate full-size float or integer copies.
    return sum(np.abs(a[i:i+128].astype(np.int32)-b[i:i+128].astype(np.int32)).sum(dtype=np.int64) for i in range(0,a.shape[0],128))/a.size

def hf(a):
    # A central fixed sub-sample, RGB16 finite-difference statistic; texture and
    # noise both contribute. Not a calibrated clean/noisy ground-truth metric.
    h,w,_=a.shape;x=a[h//4:3*h//4:2,w//4:3*w//4:2].astype(np.float32)
    d=np.diff(x,axis=1)
    l=(d[:,:,0]*0.2126+d[:,:,1]*0.7152+d[:,:,2]*0.0722)
    c=(d[:,:,0]-d[:,:,1],d[:,:,2]-d[:,:,1])
    return {"luma_abs_gradient":float(np.abs(l).mean()),"chroma_abs_gradient":float((np.abs(c[0]).mean()+np.abs(c[1]).mean())/2)}

def main():
    pa=argparse.ArgumentParser(description=__doc__)
    for name in ["lab","worker","rollback-worker","sample","portrait","highiso","nrw","older","nx","out"]:
        pa.add_argument("--"+name,type=Path,required=True)
    a=pa.parse_args();out=a.out.resolve();out.mkdir(exist_ok=True,parents=True)
    report=out/"integrated-detail.json";assert not report.exists()
    env=os.environ.copy();env["NEFKON_EXTERNAL_RENDERER"]=str(a.worker.resolve())
    def run(args):
        t=time.perf_counter();q=subprocess.run([str(x) for x in args],env=env,capture_output=True,timeout=180)
        return q,time.perf_counter()-t
    with tf.TiffFile(a.nx) as f:icc=bytes(f.pages[0].tags[34675].value);nx=f.pages[0].asarray()
    mix=[15,20,-5,-10,21,4,35,-10,10,8,-12,8,20,-5,4,-9,23,-5,17,10,-18,11,6,-9]
    grade=[32,15,9,205,24,-7,310,12,8];shared=[65,-20];tone=[20,-15,25,10,-12,10]
    flex={"native_flex_mixer":mix,"native_flex_grading":grade,"native_flex_shared":shared,"native_flex_tone":tone}
    flex_req="process=latest\npicture=flexible\n"+"".join(k.removeprefix("native_").replace("_","-")+"="+",".join(map(str,v))+"\n" for k,v in flex.items())
    cases=[
        ("nr-off",a.highiso,{"native_nr":1},"nr=off\n",True),
        ("nr-low",a.highiso,{"native_nr":2},"nr=low\n",True),
        ("nr-normal",a.highiso,{"native_nr":3},"nr=normal\n",True),
        ("nr-high",a.highiso,{"native_nr":4},"nr=high\n",True),
        ("native-dehaze-nrw",a.nrw,{"native_dehaze":7},"dehaze=7\n",True),
        ("portrait-and-dehaze",a.portrait,{"native_portrait":[1.25,-0.75],"native_dehaze":5,"native_nr":3},"portrait=1.25,-0.75\ndehaze=5\nnr=normal\n",True),
        ("native-grain",a.sample,{"native_grain":[6,2]},"grain=6,large\n",True),
        ("unsupported-nr",a.nrw,{"native_nr":4},"nr=high\n",False),
        ("unsupported-dehaze",a.older,{"native_dehaze":8},"dehaze=8\n",False),
        ("legacy-flex",a.sample,{"native_process":1,"native_picture":12,**flex},flex_req,True),
        ("legacy-default",a.sample,{},"",True)]
    rows=[]
    with tempfile.TemporaryDirectory(prefix="NefKon-detail-qa-") as tmp:
        t=Path(tmp);folder=t/"NefKon Edits";folder.mkdir();profile=t/"target.icc";profile.write_bytes(icc)
        for name,source,edits,request,supported in cases:
            raw=t/source.name;shutil.copyfile(source,raw);h=sha(source)
            recipe=folder/(raw.name+".toml")
            recipe.write_text("version = 2\n[edits]\n"+"".join(f"{k} = {v}\n" for k,v in edits.items()),encoding="utf8")
            rh=sha(recipe);options=t/"opts.txt";options.write_text(request)
            direct=t/"direct.bin";dest=t/"out.tif"
            worker=(a.rollback_worker if name.startswith("legacy-") else a.worker).resolve()
            cmd=[worker,"--nefkon-render-v2",raw,"0","0",profile,direct,options] if request else [worker,"--nefkon-render-v1",raw,"0","0",profile,direct]
            q,qt=run(cmd);k,kt=run([a.lab.resolve(),"render-recipe-with","alternate",raw,dest,profile])
            row=dict(case=name,worker_code=q.returncode,strict_code=k.returncode,worker_s=qt,host_s=kt,
                readback=q.stderr.decode("utf8","replace"),engine=k.stdout.decode("utf8","replace"))
            if supported:
                assert q.returncode==k.returncode==0 and "local RGB16 worker" in row["engine"],row
                x=rgb(direct,icc);y=tif(dest,icc);assert x.shape==y.shape
                row.update(shape=x.shape,icc_exact=True,pixel_sha=hashlib.sha256(y.tobytes()).hexdigest())
                if name=="native-grain":
                    # SDK intentionally produces fresh grain across renders.
                    direct2=t/"repeat.bin";cmd[6]=direct2
                    rep,rt=run(cmd);assert rep.returncode==0
                    z=rgb(direct2,icc)
                    repeat=diff(x,z);host_diff=diff(x,y)
                    assert repeat>0 and host_diff>0
                    assert 0.5<host_diff/repeat<2
                    row.update(stochastic=True,native_repeat_mae=repeat,host_worker_mae=host_diff,
                        repeat_ratio=host_diff/repeat,worker_mean=float(x.mean()),host_mean=float(y.mean()),repeat_mean=float(z.mean()))
                    del z;direct2.unlink()
                else:
                    assert np.array_equal(x,y),row;row["worker_pixels_equal"]=True
                if name.startswith("nr-"):row.update(hf(y))
                if name=="legacy-default":row["nx_mae"]=diff(nx,y)
                del x,y;direct.unlink();dest.unlink()
            else:
                assert q.returncode and k.returncode and not direct.exists() and not dest.exists(),row
                aut,at=run([a.lab.resolve(),"render-recipe-with","auto",raw,dest,profile])
                assert aut.returncode==0 and "native controls approximated" in aut.stdout.decode("utf8","replace")
                auto=tif(dest,icc);dest.unlink()
                rust,rt=run([a.lab.resolve(),"render-recipe-with","rust",raw,dest,profile])
                assert rust.returncode==0 and np.array_equal(auto,tif(dest,icc))
                row.update(fallback_equal=True,auto_s=at,rust_s=rt,label=aut.stdout.decode("utf8","replace"))
                del auto;dest.unlink()
            assert h==sha(raw)==sha(source) and rh==sha(recipe)
            rows.append(row);report.write_text(json.dumps(rows,indent=2),encoding="utf8");print(json.dumps(row),flush=True)
            recipe.unlink();raw.unlink()
    assert len({r["pixel_sha"] for r in rows if r["case"].startswith("nr-")})==4
    print("ALL_NATIVE_DETAIL_FINISHED",len(rows),flush=True)
if __name__=="__main__":main()
