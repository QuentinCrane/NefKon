"""Compare same-seed noisy Z30 controls and competing model outputs.
Only synthetic-noise stress evidence, not Lightroom or real high-ISO quality.
"""
import argparse,csv,json
from pathlib import Path
import numpy as np
import tifffile

def read(path):
    x=tifffile.imread(path)
    if x.dtype != np.uint16 or x.ndim != 3 or x.shape[-1]!=3:
        raise ValueError(f"expected 16-bit RGB TIFF: {path}")
    return x.astype(np.float32)/65535

def compare(reference, candidate):
    if reference.shape != candidate.shape:
        raise ValueError("mismatched dimensions")
    err=candidate-reference
    mse=float(np.mean(err**2,dtype=np.float64))
    y=lambda a: a@np.array([.2126,.7152,.0722],dtype=np.float32)
    r=y(reference);c=y(candidate)
    rg=np.diff(r,axis=1);cg=np.diff(c,axis=1)
    strong=np.abs(rg)>.02
    flat=np.abs(rg)<.002
    chroma=(err[:,:,0]-err[:,:,2])[:,:-1]
    return dict(psnr_db=-10*np.log10(mse) if mse else float('inf'),
                strong_edge_ratio=float(np.mean(np.abs(cg[strong]))/np.mean(np.abs(rg[strong]))) if np.any(strong) else None,
                strong_edge_rmse=float(np.sqrt(np.mean((cg[strong]-rg[strong])**2))) if np.any(strong) else None,
                flat_chroma_rmse=float(np.sqrt(np.mean(chroma[flat]**2))) if np.any(flat) else None)

def main():
    p=argparse.ArgumentParser();p.add_argument('baseline',type=Path);p.add_argument('challenger',type=Path);p.add_argument('output',type=Path);p.add_argument('--challenger-name',default='Okeinla');a=p.parse_args()
    rows=[]
    for d in sorted(a.baseline.iterdir()):
        if not d.is_dir():continue
        other=a.challenger/d.name
        m=json.loads((d/'metrics.json').read_text());n=json.loads((other/'metrics.json').read_text())
        for k in ('source_sha256','noise_seed','width','height','provider','runtime'):
            if k not in m or m[k]!=n[k]:raise ValueError(f'{d.name}: {k} differs')
        r=read(d/'R-reference.tif')
        for key in ('R-reference','A-plain','B-adaptive50'):
            if not np.array_equal(read(d/(key+'.tif')),read(other/(key+'.tif'))):raise ValueError(f'{d.name}: different controls {key}')
        for group,base in [('control',d),('RawNIND',d),(a.challenger_name,other)]:
            names=('A-plain','B-adaptive50') if group=='control' else ('C-rawNIND100','D-rawNIND50')
            for name in names:
                row=dict(photo=d.name,model=group,amount=name);row.update(compare(r,read(base/(name+'.tif'))));rows.append(row);print(row,flush=True)
    with a.output.open('x',encoding='utf-8',newline='') as f:
        writer=csv.DictWriter(f,fieldnames=list(rows[0]));writer.writeheader();writer.writerows(rows)
if __name__=='__main__':main()
