#!/usr/bin/env python3
"""Validate independent look IDs and dynamic levels, not vendor equivalence."""
import argparse,hashlib,json,shutil,subprocess,tempfile
from pathlib import Path
import numpy as np,tifffile as tf

def sha(p):
    with p.open("rb") as f:return hashlib.file_digest(f,"sha256").hexdigest()

def main():
    q=argparse.ArgumentParser(description=__doc__)
    for name in ("lab","icc","out"):q.add_argument("--"+name,type=Path,required=True)
    q.add_argument("--sample",type=Path,action="append",required=True)
    a=q.parse_args();out=a.out;out.mkdir(parents=True,exist_ok=True)
    report=out/"look-dynamic-matrix.json";assert not report.exists();rows=[]
    def check(raw,dest,orig,before,kind,value):
        with tf.TiffFile(dest) as f:
            p=f.pages[0];v=p.asarray()
            assert v.dtype==np.uint16 and v.ndim==3 and v.shape[2]==3
            assert bytes(p.tags[34675].value)==a.icc.read_bytes()
        assert sha(raw)==sha(orig)==before
        small=v[::8,::8].astype(np.int32)
        rec=dict(photo=orig.name,kind=kind,value=value,width=v.shape[1],height=v.shape[0],
                 sha_unchanged=True,mean=float(small.mean()),max_neutral_delta=int(np.abs(small-small[:,:,:1]).max()),
                 pixel_sha=hashlib.sha256(memoryview(v).cast("B")).hexdigest())
        rows.append(rec);report.write_text(json.dumps(rows,indent=2),encoding="utf-8");print(rec,flush=True)
        dest.unlink()
        return rec
    with tempfile.TemporaryDirectory(prefix="NefKon-look-smoke-") as tmp:
        t=Path(tmp)
        for idx,orig in enumerate(a.sample):
            raw=t/orig.name;shutil.copyfile(orig,raw);before=sha(orig);signatures=set()
            for style in range(11):
                dest=t/"result.tif"
                subprocess.run([str(a.lab),"render-with-profile","camera",str(raw),"0",str(dest),str(a.icc),str(style)],check=True,capture_output=True,timeout=180)
                rec=check(raw,dest,orig,before,"look",style)
                assert rec["pixel_sha"] not in signatures;signatures.add(rec["pixel_sha"])
                # sRGB destination ICC matrix/TRCs can round neutral channels
                # differently; exact neutrality is checked before ICC in Rust.
                if style in (3,9,10):assert rec["max_neutral_delta"]<=64
                assert not (t/"NefKon Edits").exists()
            if idx<2:
                folder=t/"NefKon Edits";folder.mkdir()
                recipe=folder/(orig.name+".toml");signatures=set()
                for level in (0.,0.25,0.5,0.75,1.):
                    recipe.write_text(f"version = 2\n[edits]\ndynamic_tone = {level}\n",encoding="utf-8");h=sha(recipe)
                    dest=t/"result.tif"
                    subprocess.run([str(a.lab),"render-recipe",str(raw),str(dest),str(a.icc)],check=True,capture_output=True,timeout=180)
                    rec=check(raw,dest,orig,before,"dynamic",level)
                    assert rec["pixel_sha"] not in signatures;signatures.add(rec["pixel_sha"])
                    assert sha(recipe)==h
                recipe.unlink();folder.rmdir()
            raw.unlink()
    print("ALL_LOOKS_FINISHED",len(rows),flush=True)

if __name__=="__main__":main()
