"""RawNIND mobile feasibility: x86 host CPU, not a phone benchmark."""
import argparse, hashlib, json, time, sys, os
from pathlib import Path
import numpy as np
import onnxruntime as ort
try:
    import psutil
except ImportError:
    psutil=None
SHA="5111f19a66a9377002e2ff4ca87de8e3303085b33e6dc11746e42ce811bf6cc1"
a=argparse.ArgumentParser()
a.add_argument("--model",required=True,type=Path)
a.add_argument("--policy",choices=["arena","bounded","pinned"],required=True)
a.add_argument("--report",required=True,type=Path)
args=a.parse_args()
h=hashlib.sha256()
with args.model.open("rb") as f:
    for chunk in iter(lambda:f.read(256*1024),b""): h.update(chunk)
assert h.hexdigest()==SHA
process=psutil.Process(os.getpid()) if psutil else None
def memory():
    if not process:return {}
    m=process.memory_info()
    return {"rss":m.rss,"peak_wset":getattr(m,"peak_wset",None),
        "private_bytes":getattr(m,"private",None)}
rng=np.random.default_rng(7219)
tone=np.linspace(.005,.4,512,dtype=np.float32).reshape(1,1,1,512)
noise=rng.normal(0,.006,size=(1,4,512,512)).astype(np.float32)
tile=np.ascontiguousarray(np.clip(tone+noise,0,1))
del tone,noise
opts=ort.SessionOptions()
opts.intra_op_num_threads=2
opts.inter_op_num_threads=1
opts.execution_mode=ort.ExecutionMode.ORT_SEQUENTIAL
opts.add_session_config_entry("session.intra_op.allow_spinning","0")
opts.add_session_config_entry("session.inter_op.allow_spinning","0")
if args.policy=="bounded":
    opts.enable_cpu_mem_arena=False
    opts.enable_mem_pattern=False
initial=memory()
t=time.perf_counter()
session=ort.InferenceSession(str(args.model),sess_options=opts,providers=["CPUExecutionProvider"])
startup=time.perf_counter()-t
inputs=[(i.name,i.shape,i.type) for i in session.get_inputs()]
outputs=[(i.name,i.shape,i.type) for i in session.get_outputs()]
assert inputs==[("input",[1,4,512,512],"tensor(float)")]
assert outputs==[("output",[1,3,1024,1024],"tensor(float)")]
assert session.get_providers()==["CPUExecutionProvider"]
after_session=memory()
binding=None
out=None
if args.policy=="pinned":
    out=np.empty((1,3,1024,1024),np.float32)
    binding=session.io_binding()
    binding.bind_cpu_input("input",tile)
    binding.bind_output("output","cpu",0,np.float32,out.shape,out.ctypes.data)
runs=[]
for _ in range(3):
    t=time.perf_counter()
    if binding:
        session.run_with_iobinding(binding)
        result=out
    else:
        result=session.run(["output"],{"input":tile})[0]
    elapsed=time.perf_counter()-t
    assert result.shape==(1,3,1024,1024) and result.dtype==np.float32 and np.isfinite(result).all()
    runs.append({"seconds":elapsed,"sha256":hashlib.sha256(result.tobytes()).hexdigest(),
        "min":float(result.min()),"max":float(result.max()),"memory":memory()})
    del result
assert len({i["sha256"] for i in runs})==1
report={"model_sha":SHA,"model_bytes":args.model.stat().st_size,"runtime":ort.__version__,
    "providers":session.get_providers(),"inputs":inputs,"outputs":outputs,"policy":args.policy,
    "threads":2,"startup_seconds":startup,"initial":initial,"after_session":after_session,
    "runs":runs,"before_release":memory(),"input_bytes":tile.nbytes,
    "output_bytes":1*3*1024*1024*4,"input_sha":hashlib.sha256(tile.tobytes()).hexdigest(),
    "scope":"Synthetic single packed 512x512 Bayer tile, desktop CPU, three repeated outputs; not Android, full-source pipeline, NPU or quality benchmark."}
if binding:
    binding.clear_binding_inputs();binding.clear_binding_outputs()
    del binding,out
del session
report["after_release"]=memory()
args.report.write_text(json.dumps(report,indent=2),encoding="utf-8")
print(json.dumps(report,indent=2))
