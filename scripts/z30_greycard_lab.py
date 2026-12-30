"""Experimental Greycard comparison. External GPL CLI is not bundled.
Provide independently downloaded original source and pinned model; no network calls.
"""
import argparse, hashlib, importlib.util,json,subprocess,time
from pathlib import Path
import numpy as np
import onnxruntime as ort
CODE='023c69ee1009cd3e1d40a39d7c8ef2d615d6bdc9353e7dac7711db12a53a50eb'
MODEL='c20aed71a45b2a984570e09d8456c54ce8eff43a334b54c7ebb480c21518f9be'
def digest(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def main():
    p=argparse.ArgumentParser();p.add_argument('code',type=Path);p.add_argument('model',type=Path);p.add_argument('output',type=Path);p.add_argument('inputs',type=Path,nargs='+');p.add_argument('--noise-seed',type=int,default=None);p.add_argument('--exe',type=Path,default=Path('target/release/examples/z30-denoise.exe'));a=p.parse_args()
    if digest(a.code)!=CODE or digest(a.model)!=MODEL:raise ValueError('unexpected Greycard source/model hash')
    spec=importlib.util.spec_from_file_location('greycard_cli',a.code);mod=importlib.util.module_from_spec(spec);spec.loader.exec_module(mod)
    sess=ort.InferenceSession(str(a.model),providers=[('CUDAExecutionProvider',{'cudnn_conv_algo_search':'HEURISTIC'})]);sess.disable_fallback()
    if sess.get_providers()[0]!='CUDAExecutionProvider':raise ValueError('CUDA unavailable')
    def run(tile):return sess.run(['rgb'],{'packed':tile})[0]
    pattern=np.array([[0,1],[1,2]])
    for src in a.inputs:
        sha=digest(src);folder=a.output/src.stem;folder.mkdir(parents=True,exist_ok=False)
        seed=None if a.noise_seed is None else (a.noise_seed ^ int(sha[:16],16))%(1<<64)
        suffix='' if seed is None else '-noisy-'+str(seed)
        subprocess.run([a.exe,'prepare'+suffix,src,folder],check=True)
        path=folder/'sensor.bin';w,h=map(int,np.fromfile(path,'<u4',2));raw=np.fromfile(path,'<f4',offset=8).reshape(h,w)
        t=time.perf_counter();aa,bb,noiseinfo=mod.estimate_noise(raw,pattern);print(src.stem,'noise',aa,bb,flush=True)
        rgb=mod.denoise_mosaic(raw,pattern,aa,bb,run,tile=768,margin=96)
        if rgb.shape!=(h,w,3) or not np.isfinite(rgb).all():raise ValueError('invalid output')
        infer=time.perf_counter()-t;rgb.astype('<f4',copy=False).tofile(folder/'camera.bin');del rgb,raw
        subprocess.run([a.exe,'finish'+suffix,src,folder],check=True)
        if sha!=digest(src):raise ValueError('source changed')
        (folder/'metrics.json').write_text(json.dumps(dict(width=w,height=h,source_sha256=sha,noise_seed=str(seed),model_sha256=MODEL,provider='CUDAExecutionProvider',runtime=ort.__version__,overlap=192,restore_s=infer,noise_a=aa.tolist(),noise_b=bb.tolist()),indent=2))
        for name in ('sensor.bin','camera.bin'):(folder/name).unlink()
        print(src.stem,'finished',infer,flush=True)
if __name__=='__main__':main()
