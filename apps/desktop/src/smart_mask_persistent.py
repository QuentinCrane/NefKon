"""Persistent local smart mask worker. One verified ORT session per backend."""
import baseline as b
import smart_mask_coreml_cache as cache
import argparse, collections, hashlib, json, os, pathlib, platform, stat, sys, threading, time
from dataclasses import dataclass
import numpy as np
import onnxruntime as ort

MODES={'cpu':'CPUExecutionProvider','cuda':'CUDAExecutionProvider','coreml':'CoreMLExecutionProvider'}

def emit(**data): print(json.dumps(data,ensure_ascii=True,allow_nan=False),flush=True)

def signature(p):
 s=p.stat();return (s.st_size,s.st_mtime_ns,s.st_ctime_ns,s.st_dev,s.st_ino)

SELECTED_SHA = "50400e26ea62ccd94c4bf363813db3010f2b61ec7d44cfaaa2cda4ca2f9908ab"
SELECTED_SIZE = 172283417


def windows_cpu_selected(backend):
 # CPU-only on the verified Windows runtime/architecture. CUDA can use a
 # different convolution kernel for compact queries and is not byte-exact.
 return sys.platform=="win32" and backend=="cpu" and ort.__version__=="1.22.0" and platform.machine().lower() in ("amd64","x86_64")

class Session:
 def __init__(self,model,backend,gpu_limit,cache_root=None):
  self.selected=False;self.selected_signature=None;self.allow_selected=True
  self.model=model;self.backend=backend;self.gpu_limit=gpu_limit
  self.session=None;self.model_signature=None;self.nodes=None;self.requested=MODES[backend];self.profile_path=None
  self.cache_root=cache_root or cache.default_root();self.cache_lease=None;self.cache_state='off';self.cache_ms=0.
 def close(self):
  # Release ORT before allowing another process to replace compiled files.
  self.session=None
  if self.cache_lease is not None:self.cache_lease.close();self.cache_lease=None
 def check_identity(self):
  if self.model_signature is not None and signature(self.model)!=self.model_signature:raise RuntimeError('model changed; restart required')
  if self.selected and signature(self.model.with_name('detr-selected.onnx'))!=self.selected_signature:raise RuntimeError('selected query model changed; restart required')
 def original_bytes(self,check,st):
  if st[0]!=b.SIZE:raise RuntimeError('unpinned model bytes')
  # Load one immutable verified snapshot; ORT never reopens a mutable model path.
  with self.model.open('rb') as f:data=f.read(b.SIZE+1)
  check()
  if len(data)!=b.SIZE or hashlib.sha256(data).hexdigest()!=b.SHA or signature(self.model)!=st:raise RuntimeError('unpinned model bytes')
  return data
 def init(self,check,out_dir):
  check();t=time.perf_counter();st=signature(self.model)
  data=self.original_bytes(check,st)
  selected=self.model.with_name("detr-selected.onnx")
  if sys.platform=="darwin" and os.path.lexists(selected):
   ordinary(selected,"file")
   self.selected_signature=signature(selected)
   del data
   with selected.open("rb") as f:data=f.read(SELECTED_SIZE+1)
   if len(data)!=SELECTED_SIZE or hashlib.sha256(data).hexdigest()!=SELECTED_SHA:raise RuntimeError("unpinned selected query model")
   self.selected=True
  elif self.allow_selected and windows_cpu_selected(self.backend) and os.path.lexists(selected):
   # An optional local accelerator must never invalidate the original model.
   # Free the verified original snapshot before reading the selected graph.
   del data
   try:
    ordinary(selected,"file")
    stamp=signature(selected)
    if stamp[0]!=SELECTED_SIZE:raise ValueError("unpinned selected query model")
    with selected.open("rb") as f:data=f.read(SELECTED_SIZE+1)
    check()
    if len(data)!=SELECTED_SIZE or hashlib.sha256(data).hexdigest()!=SELECTED_SHA or signature(selected)!=stamp:raise ValueError("unpinned selected query model")
    self.selected=True;self.selected_signature=stamp
   except (OSError,ValueError,RuntimeError):
    check()
    # Avoid holding an invalid large optional snapshot while reloading.
    if "data" in locals():del data
    self.allow_selected=False;self.selected=False;self.selected_signature=None
    data=self.original_bytes(check,st)
  hash_ms=(time.perf_counter()-t)*1000;check()
  if self.requested not in ort.get_available_providers():raise RuntimeError(f'{self.requested} unavailable')
  so=ort.SessionOptions();so.intra_op_num_threads=4;so.inter_op_num_threads=1;so.graph_optimization_level=ort.GraphOptimizationLevel.ORT_ENABLE_ALL;so.enable_cpu_mem_arena=False;so.enable_mem_pattern=False;so.enable_profiling=True;so.profile_file_prefix=str(out_dir/'ort');so.log_severity_level=3
  # Yield CPU cores while Core ML or another operator owns the work.
  if sys.platform=="darwin":
   so.add_session_config_entry("session.intra_op.allow_spinning","0")
   so.add_session_config_entry("session.inter_op.allow_spinning","0")
  providers=[self.requested]
  if self.backend=='cuda':providers=[(self.requested,{'gpu_mem_limit':str(self.gpu_limit*1024**2),'arena_extend_strategy':'kSameAsRequested','cudnn_conv_algo_search':'HEURISTIC','use_tf32':'0'}),'CPUExecutionProvider']
  elif self.backend=='coreml':
   options={'ModelFormat':'NeuralNetwork' if sys.platform=='darwin' else 'MLProgram','MLComputeUnits':'ALL'}
   if sys.platform=='darwin':
    started=time.perf_counter()
    # Bind compiled artifacts to both verified weight identities, runtime and
    # compiler settings; source code hash invalidates material worker changes.
    version=hashlib.sha256(pathlib.Path(__file__).read_bytes()+pathlib.Path(b.__file__).read_bytes()).hexdigest()
    key=cache.make_key(b.SHA,SELECTED_SHA if self.selected else None,ort.__version__,options,version)
    self.cache_lease=cache.CacheLease.acquire(self.cache_root,key,check)
    self.cache_state=self.cache_lease.state if self.cache_lease is not None else 'bypass'
    self.cache_ms=(time.perf_counter()-started)*1000
    if self.cache_lease is not None:options={**options,'ModelCacheDirectory':str(self.cache_lease.path)}
   providers=[(self.requested,options),'CPUExecutionProvider']
  t=time.perf_counter()
  try:self.session=ort.InferenceSession(data,sess_options=so,providers=providers)
  except Exception:
   check()
   if self.selected and windows_cpu_selected(self.backend):
    # Optional graph initialization failed; use the same CPU provider and
    # original pinned model. Never substitute a different backend.
    del data
    self.allow_selected=False;self.selected=False;self.selected_signature=None
    data=self.original_bytes(check,st)
    self.session=ort.InferenceSession(data,sess_options=so,providers=providers)
   else:
    # A failed optional compiled cache never changes the provider. Retry this
    # exact verified model and same CoreML options without the cached files.
    if self.cache_lease is None:raise
    self.cache_lease.close();self.cache_lease=None;cache.clear(self.cache_root);self.cache_state='bypass'
    options=dict(options);options.pop('ModelCacheDirectory',None)
    self.session=ort.InferenceSession(data,sess_options=so,providers=[(self.requested,options),'CPUExecutionProvider'])
  del data;self.session.disable_fallback();load_ms=(time.perf_counter()-t)*1000;check()
  if self.session.get_providers()[0]!=self.requested:raise RuntimeError('requested provider could not be initialized')
  spec={v.name:v for v in self.session.get_inputs()}
  if set(spec)!={'pixel_values','pixel_mask'} or spec['pixel_values'].type!='tensor(float)' or spec['pixel_mask'].type!='tensor(int64)' or spec['pixel_mask'].shape[1:]!=[64,64]:raise RuntimeError('unexpected model input contract')
  if signature(self.model)!=st:raise RuntimeError('model changed during initialization')
  self.model_signature=st
  return hash_ms,load_ms
 def request(self,a):
  start=time.perf_counter();stop=threading.Event();cancelled=threading.Event();run=[None];peak=[0];proc=b.psutil.Process() if b.psutil else None
  def check():
   if cancelled.is_set() or a.cancel_file.exists():raise b.Cancelled('cancelled')
  def watch():
   while not stop.is_set():
    if proc:peak[0]=max(peak[0],proc.memory_info().rss)
    if a.cancel_file.exists():
     cancelled.set()
     if run[0] is not None:run[0].terminate=True
    stop.wait(.02)
  monitor=threading.Thread(target=watch,daemon=True);monitor.start()
  try:
   check();self.check_identity();t=time.perf_counter();source_sha=b.digest(a.source_rgb,check);source_size,x=b.read_rgb_png(a.source_rgb,a.short_edge,a.long_edge);h,w=x.shape[2:];check();preprocess_ms=(time.perf_counter()-t)*1000
   a.out_dir.mkdir(parents=True)
   cold=self.session is None
   hash_ms,load_ms=self.init(check,a.out_dir) if cold else (0.,0.)
   self.check_identity();
   if self.session.get_providers()[0]!=self.requested:raise RuntimeError('provider changed; restart required')
   run[0]=ort.RunOptions();t=time.perf_counter()
   try:
    outputs=['logits','pred_masks']+(['query_ids'] if self.selected else [])
    logits,masks,*indices=self.session.run(outputs,{'pixel_values':x,'pixel_mask':np.ones((1,64,64),np.int64)},run_options=run[0])
   except Exception:
    check()
    if not (self.selected and windows_cpu_selected(self.backend)):raise
    # A selected-query runtime failure is recoverable without changing the
    # requested provider. Invalidate the ORT session proof, then retry once.
    if cold:
     profile=pathlib.Path(self.session.end_profiling())
     if profile.is_file():profile.unlink()
    self.close();self.nodes=None;self.allow_selected=False;self.selected=False;self.selected_signature=None
    hash_retry,load_retry=self.init(check,a.out_dir)
    hash_ms+=hash_retry;load_ms+=load_retry;cold=True
    run[0]=ort.RunOptions();t=time.perf_counter()
    logits,masks=self.session.run(['logits','pred_masks'],{'pixel_values':x,'pixel_mask':np.ones((1,64,64),np.int64)},run_options=run[0]);indices=[]
   finally:run[0]=None
   infer_ms=(time.perf_counter()-t)*1000;check()
   query_ids=indices[0] if self.selected else None
   if self.session.get_providers()[0]!=self.requested:raise RuntimeError('provider changed during run')
   t=time.perf_counter()
   if cold:
    profile=pathlib.Path(self.session.end_profiling());check()
    self.nodes=dict(collections.Counter(e.get('args',{}).get('provider') for e in json.loads(profile.read_text(encoding='utf-8')) if e.get('cat')=='Node' and e.get('args',{}).get('provider')))
    if not self.nodes.get(self.requested,0):raise RuntimeError('requested provider ran no nodes')
    profile.unlink()
   profiling_ms=(time.perf_counter()-t)*1000
   t=time.perf_counter();chosen,discarded=b.select_masks(logits,masks,w,h,a.score_threshold,check,query_ids=query_ids);post_ms=(time.perf_counter()-t)*1000
   t=time.perf_counter();items=[]
   for index,(item,alpha) in enumerate(chosen):
    check();assert alpha.shape==(h,w) and alpha.dtype==np.uint8
    data=alpha.tobytes(order='C');name=f'mask-{index:03d}.gray8'
    with (a.out_dir/name).open('xb') as f:f.write(data)
    item.update(file=name,coverage=float(np.count_nonzero(alpha)/alpha.size),sha256=hashlib.sha256(data).hexdigest(),bytes=len(data));items.append(item)
   check();self.check_identity()
   if b.digest(a.source_rgb,check)!=source_sha:raise RuntimeError('source changed during inference')
   write_ms=(time.perf_counter()-t)*1000
   cache_ms=self.cache_ms if cold else 0.
   if cold and self.cache_lease is not None:
    tcache=time.perf_counter()
    if not self.cache_lease.seal(check):self.cache_state='bypass'
    cache_ms+=(time.perf_counter()-tcache)*1000
   manifest={'version':1,'request_id':a.request_id,'width':w,'height':h,'source_width':source_size[0],'source_height':source_size[1],'backend':self.backend,'provider_nodes':self.nodes,'provider_evidence':'first successful session run; same fixed session thereafter','model_sha256':b.SHA,'source_sha256':source_sha,'score_threshold':a.score_threshold,'mask_threshold':.5,'overlap_area_threshold':.8,'load_ms':load_ms,'inference_ms':infer_ms,'post_ms':post_ms,'elapsed_ms':(time.perf_counter()-start)*1000,'peak_rss_bytes_observed':peak[0] if proc else None,'discarded':discarded,'items':items,'cold':cold,'selected_query_model':self.selected,'model_hash_ms':hash_ms,'preprocess_ms':preprocess_ms,'profiling_ms':profiling_ms,'write_ms':write_ms,'compiled_cache':self.cache_state if cold or self.backend!='coreml' else 'warm','compiled_cache_ms':cache_ms}
   temp=a.out_dir/'manifest.json.part';temp.write_text(json.dumps(manifest,ensure_ascii=True,indent=2),encoding='utf-8');check();os.replace(temp,a.out_dir/'manifest.json')
   return manifest
  finally:stop.set();monitor.join(timeout=.25)

@dataclass
class Request:
 request_id:str;source_rgb:pathlib.Path;out_dir:pathlib.Path;cancel_file:pathlib.Path;short_edge:int;long_edge:int;score_threshold:float

def ordinary(path,kind):
 s=path.lstat()
 if stat.S_ISLNK(s.st_mode) or getattr(s,'st_file_attributes',0)&getattr(stat,'FILE_ATTRIBUTE_REPARSE_POINT',0x400):raise ValueError('redirected request path')
 if not (stat.S_ISDIR(s.st_mode) if kind=='dir' else stat.S_ISREG(s.st_mode)):raise ValueError('invalid request path type')

def parse(data,root):
 if not isinstance(data,dict) or set(data)!={'version','request_id','source_rgb','out_dir','cancel_file','short_edge','long_edge','score_threshold'} or data.get('version')!=1:raise ValueError('malformed request')
 rid=data['request_id']
 if not isinstance(rid,str) or not (1<=len(rid)<=80) or not all(c.isascii() and (c.isalnum() or c in '-_') for c in rid):raise ValueError('invalid request id')
 for field in ('source_rgb','out_dir','cancel_file'):
  p=data[field]
  if not isinstance(p,str) or not (1<=len(p)<=8192) or not pathlib.Path(p).is_absolute():raise ValueError('invalid absolute path')
 if type(data['short_edge']) is not int or type(data['long_edge']) is not int or type(data['score_threshold']) not in (int,float):raise ValueError('invalid budget')
 short,long,threshold=data['short_edge'],data['long_edge'],data['score_threshold']
 if not (200<=short<=512 and short<=long<=768 and .5<=threshold<=.95):raise ValueError('invalid inference budget')
 req=Request(rid,pathlib.Path(data['source_rgb']),pathlib.Path(data['out_dir']),pathlib.Path(data['cancel_file']),short,long,float(threshold))
 expected=root/('request-'+rid)
 ordinary(root,'dir');ordinary(expected,'dir')
 if expected.resolve(strict=True).parent!=root:raise ValueError('redirected request directory')
 if (req.source_rgb,req.out_dir,req.cancel_file)!=(expected/'source.png',expected/'output',expected/'cancel'):raise ValueError('request paths outside fixed request directory')
 ordinary(req.source_rgb,'file')
 if os.path.lexists(req.out_dir):raise ValueError('output directory must be new')
 if os.path.lexists(req.cancel_file):ordinary(req.cancel_file,'file')
 return req

def main():
 p=argparse.ArgumentParser();p.add_argument('--model',required=True,type=pathlib.Path);p.add_argument('--backend',choices=MODES,required=True);p.add_argument('--gpu-limit-mib',type=int,default=2048);p.add_argument('--session-root',required=True,type=pathlib.Path);p.add_argument('--cache-root',type=pathlib.Path);a=p.parse_args()
 if not 512<=a.gpu_limit_mib<=4096:raise ValueError('invalid memory budget')
 if not a.session_root.is_absolute():raise ValueError('session root must be absolute')
 ordinary(a.session_root,'dir');root=a.session_root.resolve(strict=True)
 session=Session(a.model,a.backend,a.gpu_limit_mib,a.cache_root);emit(version=1,ready=True,backend=a.backend)
 # Bounded sequential stdin protocol; host owns one process/one in-flight job, cancellation via per-job flag.
 try:
  while True:
   line=sys.stdin.buffer.readline(65537)
   if not line:return
   if len(line)>65536 or not line.endswith(b'\n'):emit(ok=False,error='oversized/truncated command',fatal=True);return
   rid=None
   try:
    data=json.loads(line)
    if data=={'version':1,'shutdown':True}:emit(ok=True,shutdown=True);return
    rid=data.get('request_id') if isinstance(data,dict) else None
    req=parse(data,root)
   except Exception as e:emit(ok=False,request_id=rid,error=str(e),fatal=False);continue
   try:
    manifest=session.request(req);emit(ok=True,request_id=req.request_id,items=len(manifest['items']),cold=manifest['cold'],selected_query_model=manifest['selected_query_model'],inference_ms=manifest['inference_ms'])
   except b.Cancelled as e:
    # Restart process on any cancellation to avoid uncertain ORT/driver state and stale provider profiling.
    emit(ok=False,request_id=req.request_id,error=str(e),cancelled=True,fatal=True);return
   except Exception as e:
    emit(ok=False,request_id=req.request_id,error=str(e),fatal=True);return
 finally:session.close()
if __name__=='__main__':main()
