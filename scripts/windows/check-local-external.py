#!/usr/bin/env python3
"""Validate an explicitly configured local RGB16 process against owned references.
No vendor SDK imports, no original-file writes, no network or paid services.
"""
import argparse, hashlib, json, os, shutil, struct, subprocess, tempfile, time
from pathlib import Path
import numpy as np
import tifffile as tf

def sha(p):
    with p.open("rb") as f:return hashlib.file_digest(f,"sha256").hexdigest()

def execute(args,env):
    t=time.perf_counter()
    p=subprocess.run([str(x) for x in args],env=env,capture_output=True,timeout=180)
    return p,round(time.perf_counter()-t,3)

def read_tiff(path):
    with tf.TiffFile(path) as f:
        p=f.pages[0];a=p.asarray()
        assert a.dtype==np.uint16 and a.ndim==3 and a.shape[-1]==3
        return a,bytes(p.tags[34675].value),p.tags["Orientation"].value if "Orientation" in p.tags else 1

def read_frame(path,profile):
    with path.open("rb") as f:
        magic,w,h,n=struct.unpack("<8sIII",f.read(20))
        assert magic==b"NFRGB16\0" and n==len(profile) and f.read(n)==profile
        a=np.fromfile(f,dtype="<u2").reshape(h,w,3)
        assert path.stat().st_size==20+n+w*h*6
    return a

def metric(a,b):
    assert a.shape==b.shape
    total=0;mx=0
    for i in range(0,a.shape[0],128):
        d=np.abs(a[i:i+128].astype(np.int32)-b[i:i+128].astype(np.int32))
        total+=d.sum(dtype=np.int64);mx=max(mx,int(d.max()))
    return float(total/a.size),mx

def save(path,rows):
    path.write_text(json.dumps(rows,ensure_ascii=False,indent=2),encoding="utf-8")

def main():
    par=argparse.ArgumentParser(description=__doc__)
    for name in ("lab","worker","reference","samples","out"):
        par.add_argument("--"+name,type=Path,required=True)
    par.add_argument("--photo",action="append",required=True)
    args=par.parse_args()
    lab=args.lab.resolve();worker=args.worker.resolve();out=args.out.resolve()
    out.mkdir(parents=True,exist_ok=True);report=out/"direct-profile-matrix.json"
    if report.exists():raise FileExistsError(report)
    env=os.environ.copy();env["NEFKON_EXTERNAL_RENDERER"]=str(worker)
    rows=[]
    with tempfile.TemporaryDirectory(prefix="NefKon-external-qa-") as temp:
        t=Path(temp)
        for name in args.photo:
            src=args.samples/(name+".NEF");raw=t/src.name;shutil.copyfile(src,raw);before=sha(src)
            for ev in (0,1):
                reference=args.reference/f"PT-{ev}"/(name+".TIF")
                b,profile,orientation=read_tiff(reference);assert orientation==1
                icc=t/"target.icc";icc.write_bytes(profile)
                direct=t/"worker.rgb16"
                k,worker_dt=execute([worker,"--nefkon-render-v1",raw,ev,0,icc,direct],env)
                if k.returncode:raise RuntimeError(k.stderr.decode("utf-8","replace"))
                direct_pixels=read_frame(direct,profile)
                dest=t/"export.tif"
                k,total_dt=execute([lab,"render-with-profile","alternate",raw,ev,dest,icc],env)
                if k.returncode:raise RuntimeError(k.stderr.decode("utf-8","replace"))
                a,tag,orient=read_tiff(dest)
                assert tag==profile and orient==orientation
                assert "local RGB16 worker" in k.stdout.decode("utf-8","replace")
                assert np.array_equal(a,direct_pixels)
                assert sha(raw)==sha(src)==before
                assert not (t/"NefKon Edits").exists()
                mae,mx=metric(a,b)
                row=dict(photo=name,ev=ev,width=a.shape[1],height=a.shape[0],icc_exact=True,
                    worker_pixels_equal=True,raw_sha_unchanged=True,nx_mae=mae,nx_max_delta=mx,
                    worker_seconds=worker_dt,export_seconds=total_dt)
                rows.append(row);save(report,rows);print(json.dumps(row),flush=True)
                direct.unlink();dest.unlink()
            raw.unlink()
    print("ALL_DIRECT_PROFILE_CASES_FINISHED",len(rows),flush=True)

if __name__=="__main__": main()
