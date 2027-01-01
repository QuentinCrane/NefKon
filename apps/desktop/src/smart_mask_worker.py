"""Offline, bounded DETR R50 Panoptic mask worker for NefKon.
Upstream facebookresearch/detr Apache-2.0; Xenova HF Staff ONNX conversion.
The official COCO panoptic sparse class IDs are embedded, NOT HF config's
incorrect unmerged COCO-Stuff names. No downloads, pickle or remote model code.
"""
import argparse, collections, hashlib, json, os, pathlib, threading, time, sys
import numpy as np
from PIL import Image
import onnxruntime as ort
try: import psutil
except ImportError: psutil=None
SHA='f41a80cd659d1ae2e4981f2423955d983d28657d747e965ddc980b7768042de1'
SIZE=172282717
# Authoritative category names and IDs: COCO panopticapi/panoptic_coco_categories.json.
# IDs <=90 in this table are instance/thing labels; all others are stuff.
CLASS_DATA='1:person|2:bicycle|3:car|4:motorcycle|5:airplane|6:bus|7:train|8:truck|9:boat|10:traffic light|11:fire hydrant|13:stop sign|14:parking meter|15:bench|16:bird|17:cat|18:dog|19:horse|20:sheep|21:cow|22:elephant|23:bear|24:zebra|25:giraffe|27:backpack|28:umbrella|31:handbag|32:tie|33:suitcase|34:frisbee|35:skis|36:snowboard|37:sports ball|38:kite|39:baseball bat|40:baseball glove|41:skateboard|42:surfboard|43:tennis racket|44:bottle|46:wine glass|47:cup|48:fork|49:knife|50:spoon|51:bowl|52:banana|53:apple|54:sandwich|55:orange|56:broccoli|57:carrot|58:hot dog|59:pizza|60:donut|61:cake|62:chair|63:couch|64:potted plant|65:bed|67:dining table|70:toilet|72:tv|73:laptop|74:mouse|75:remote|76:keyboard|77:cell phone|78:microwave|79:oven|80:toaster|81:sink|82:refrigerator|84:book|85:clock|86:vase|87:scissors|88:teddy bear|89:hair drier|90:toothbrush|92:banner|93:blanket|95:bridge|100:cardboard|107:counter|109:curtain|112:door-stuff|118:floor-wood|119:flower|122:fruit|125:gravel|128:house|130:light|133:mirror-stuff|138:net|141:pillow|144:platform|145:playingfield|147:railroad|148:river|149:road|151:roof|154:sand|155:sea|156:shelf|159:snow|161:stairs|166:tent|168:towel|171:wall-brick|175:wall-stone|176:wall-tile|177:wall-wood|178:water-other|180:window-blind|181:window-other|184:tree-merged|185:fence-merged|186:ceiling-merged|187:sky-other-merged|188:cabinet-merged|189:table-merged|190:floor-other-merged|191:pavement-merged|192:mountain-merged|193:grass-merged|194:dirt-merged|195:paper-merged|196:food-other-merged|197:building-other-merged|198:rock-merged|199:wall-other-merged|200:rug-merged'
CATEGORIES={int(i):name for i,name in (entry.split(':',1) for entry in CLASS_DATA.split('|'))}
assert len(CATEGORIES)==133 and CATEGORIES[187]=='sky-other-merged' and CATEGORIES[192]=='mountain-merged'
MEAN=np.array([.485,.456,.406],np.float32);STD=np.array([.229,.224,.225],np.float32)
MAX_INPUT_PIXELS=100_000_000
MAX_OUTPUT_PIXELS=768*768
class Cancelled(RuntimeError):pass

def digest(path,check):
 h=hashlib.sha256()
 with path.open('rb') as f:
  while True:
   check();b=f.read(1024*1024)
   if not b:break
   h.update(b)
 return h.hexdigest()
def sigmoid(x):return 1./(1.+np.exp(-np.clip(x,-88,88)))
def softmax(x):
 e=np.exp(x-x.max(-1,keepdims=True));return e/e.sum(-1,keepdims=True)
def read_rgb_png(path,short,long):
 # The host supplies an already EXIF-oriented, unpadded RGB PNG of the full photo.
 with Image.open(path) as image:
  if image.format!='PNG' or image.mode!='RGB' or image.getexif().get(274,1) not in (None,1):raise ValueError('source must be EXIF-positive RGB PNG')
  source_w,source_h=image.size
  if not (1<=source_w<=16384 and 1<=source_h<=16384 and source_w*source_h<=MAX_INPUT_PIXELS):raise ValueError('source exceeds limits')
  scale=min(short/min(source_w,source_h),long/max(source_w,source_h))
  w,h=max(1,round(source_w*scale)),max(1,round(source_h*scale))
  if w*h>MAX_OUTPUT_PIXELS:raise ValueError('working canvas exceeds pixel cap')
  # Make the model's final contiguous CHW array directly. Normalize in place
  # in precisely the old float32 operation order; no intermediate HWC float
  # arrays and no final float transpose/copy.
  x=np.ascontiguousarray(np.asarray(image.resize((w,h),Image.Resampling.BILINEAR)).transpose(2,0,1),dtype=np.float32)[None]
  np.divide(x,255.,out=x)
  np.subtract(x,MEAN[None,:,None,None],out=x)
  np.divide(x,STD[None,:,None,None],out=x)
 return (source_w,source_h),x

def resize_probability(mask,w,h):
 return np.asarray(Image.fromarray(sigmoid(mask).astype(np.float32),mode='F').resize((w,h),Image.Resampling.BILINEAR),np.float32)

def select_masks(logits,masks,w,h,threshold,check,query_ids=None):
 row_count=100 if query_ids is None else query_ids.size
 if logits.shape!=(1,100,251) or masks.shape!=(1,row_count,(h+3)//4,(w+3)//4) or not (np.isfinite(logits).all() and np.isfinite(masks).all()):raise RuntimeError('invalid model outputs')
 probabilities=softmax(logits[0]); labels=probabilities.argmax(-1); scores=probabilities.max(-1)
 candidates=[i for i,(c,s) in enumerate(zip(labels,scores)) if s>threshold and int(c) in CATEGORIES]
 if query_ids is None: row_for=range(100)
 else:
  if (query_ids.dtype!=np.int64 or query_ids.ndim!=1 or not 1<=query_ids.size<=100
      or query_ids[0]!=0 or query_ids[-1]>=100 or not np.all(query_ids[1:]>query_ids[:-1])):
   raise RuntimeError('invalid selected query tensor')
  row_for=np.full(100,-1,np.int16);row_for[query_ids]=np.arange(query_ids.size,dtype=np.int16)
  required=(scores>threshold)&(labels!=250)
  if np.any(row_for[required]<0):raise RuntimeError('incomplete DETR mask selection')
 if not candidates:return [],[]
 if len(candidates)==1:
  # A lone candidate has no competitive overlap. Softmax scores are positive,
  # so genuine probability > .5 necessarily has positive weighted support.
  i=candidates[0];check();c=int(labels[i]);prob=resize_probability(masks[0,row_for[i]],w,h);weighted=prob*scores[i]
  support=int(np.count_nonzero(weighted>=.5));win=int(np.count_nonzero(weighted>0))
  region=prob>.5
  if not win or not support or win/support<=.8 or not region.any():
   return [],[{'query':i,'category_id':c,'support':support,'won':win}]
  alpha=np.zeros((h,w),np.uint8)
  alpha[region]=np.rint(np.clip((prob[region]-.5)*2.,0.,1.)*255.).astype(np.uint8)
  if not alpha.any():return [],[]
  item={'category_id':c,'name':CATEGORIES[c],'isthing':c<=90,'instance_index':i if c<=90 else None,'confidence':float(scores[i]),'queries':[i]}
  return [(item,alpha)],[]
 # Stream score-weighted competition with only one extra float32 canvas.
 # The winning probability is retained at each pixel, not all candidate rasters.
 best=np.zeros((h,w),np.float32); winner=np.full((h,w),-1,np.int16)
 winning_prob=np.zeros((h,w),np.float32);support_counts={}
 for i in candidates:
  check(); prob=resize_probability(masks[0,row_for[i]],w,h);weighted=prob*scores[i]
  support_counts[i]=int(np.count_nonzero(weighted>=.5))
  # Competing regions and weighted support ratio follow DETR panoptic; unsupported pixels are removed below.
  better=weighted>best;np.copyto(best,weighted,where=better);np.copyto(winner,np.int16(i),where=better);np.copyto(winning_prob,prob,where=better)
 # Every accepted region uses the same ramp from its winning probability.
 # Compute it once, in the original float32 operation order, instead of
 # gathering/scattering float samples once per output candidate.
 del best,prob,weighted,better
 positive=winning_prob>.5
 np.subtract(winning_prob,.5,out=winning_prob)
 np.multiply(winning_prob,2.,out=winning_prob)
 np.clip(winning_prob,0.,1.,out=winning_prob)
 np.multiply(winning_prob,255.,out=winning_prob)
 np.rint(winning_prob,out=winning_prob)
 ramp=winning_prob.astype(np.uint8);del winning_prob
 stuff={};objects=[];discarded=[]
 for i in candidates:
  check(); c=int(labels[i])
  raw_region=winner==i;support=support_counts[i];win=int(np.count_nonzero(raw_region))
  region=raw_region&positive
  # HF reference overlap uses score-weighted probability support before clipping.
  # For photography, additionally clip the winning region by genuine mask probability.
  if not win or not support or win/support<=.8 or not region.any():
   discarded.append({'query':i,'category_id':c,'support':support,'won':win});continue
  # Soft confidence ramp, zero outside supported winner. Does not invent edge detail.
  alpha=np.multiply(ramp,raw_region,dtype=np.uint8)
  if not alpha.any():continue
  item={'category_id':c,'name':CATEGORIES[c],'isthing':c<=90,'instance_index':i if c<=90 else None,'confidence':float(scores[i]),'queries':[i]}
  if c<=90:objects.append((item,alpha))
  elif c not in stuff:stuff[c]=(item,alpha)
  else:
   prior,prior_alpha=stuff[c];prior['queries'].append(i);prior['confidence']=max(prior['confidence'],float(scores[i]));np.maximum(prior_alpha,alpha,out=prior_alpha)
 ordered=objects+[stuff[key] for key in sorted(stuff)]
 # Deterministic stable order, scene masks first, objects next by original query.
 ordered.sort(key=lambda item:(item[0]['isthing'],item[0]['category_id'],item[0]['instance_index'] if item[0]['instance_index'] is not None else -1))
 return ordered,discarded

def main():
 p=argparse.ArgumentParser();p.add_argument('--model',type=pathlib.Path,required=True);p.add_argument('--source-rgb',type=pathlib.Path,required=True);p.add_argument('--out-dir',type=pathlib.Path,required=True);p.add_argument('--cancel-file',type=pathlib.Path,required=True);p.add_argument('--backend',choices=['cpu','cuda','coreml'],default='cpu');p.add_argument('--short-edge',type=int,default=512);p.add_argument('--long-edge',type=int,default=768);p.add_argument('--gpu-limit-mib',type=int,default=2048);p.add_argument('--score-threshold',type=float,default=.5);a=p.parse_args()
 if not (200<=a.short_edge<=512 and a.short_edge<=a.long_edge<=768 and 512<=a.gpu_limit_mib<=4096 and .5<=a.score_threshold<=.95):raise ValueError('invalid inference budget')
 if a.out_dir.exists():raise FileExistsError('output directory must be new')
 stop=threading.Event();cancelled=threading.Event();run=[None];peak=[0];proc=psutil.Process() if psutil else None
 def check():
  if cancelled.is_set() or a.cancel_file.exists():raise Cancelled('cancelled')
 def watch():
  while not stop.is_set():
   if proc:peak[0]=max(peak[0],proc.memory_info().rss)
   if a.cancel_file.exists():
    cancelled.set()
    if run[0] is not None:run[0].terminate=True
   stop.wait(.04)
 monitor=threading.Thread(target=watch,daemon=True);monitor.start()
 try:
  start=time.perf_counter();check()
  if a.model.stat().st_size!=SIZE or digest(a.model,check)!=SHA:raise RuntimeError('unpinned model bytes')
  source_sha=digest(a.source_rgb,check);source_size,x=read_rgb_png(a.source_rgb,a.short_edge,a.long_edge);h,w=x.shape[2:];check()
  a.out_dir.mkdir(parents=True)
  requested={'cpu':'CPUExecutionProvider','cuda':'CUDAExecutionProvider','coreml':'CoreMLExecutionProvider'}[a.backend]
  if requested not in ort.get_available_providers():raise RuntimeError(f'{requested} unavailable')
  so=ort.SessionOptions();so.intra_op_num_threads=4;so.inter_op_num_threads=1;so.graph_optimization_level=ort.GraphOptimizationLevel.ORT_ENABLE_ALL;so.enable_profiling=True;so.profile_file_prefix=str(a.out_dir/'ort');so.log_severity_level=3
  providers=[requested]
  if a.backend=='cuda':providers=[(requested,{'gpu_mem_limit':str(a.gpu_limit_mib*1024**2),'arena_extend_strategy':'kSameAsRequested','cudnn_conv_algo_search':'HEURISTIC','use_tf32':'0'}),'CPUExecutionProvider']
  elif a.backend=='coreml':providers=[(requested,{'ModelFormat':'NeuralNetwork' if sys.platform=='darwin' else 'MLProgram','MLComputeUnits':'ALL'}),'CPUExecutionProvider']
  t=time.perf_counter();session=ort.InferenceSession(str(a.model),sess_options=so,providers=providers);load_ms=(time.perf_counter()-t)*1000;check()
  if session.get_providers()[0]!=requested:raise RuntimeError('requested provider could not be initialized')
  spec={v.name:v for v in session.get_inputs()}
  if set(spec)!={'pixel_values','pixel_mask'} or spec['pixel_values'].type!='tensor(float)' or spec['pixel_mask'].type!='tensor(int64)' or spec['pixel_mask'].shape[1:]!=[64,64]:raise RuntimeError('unexpected model input contract')
  # Pinned conversion exports a static 64x64 pixel mask. Our input is one unpadded image, so all entries are valid.
  inputs={'pixel_values':x,'pixel_mask':np.ones((1,64,64),np.int64)}
  run[0]=ort.RunOptions();t=time.perf_counter()
  logits,masks=session.run(['logits','pred_masks'],inputs,run_options=run[0]);infer_ms=(time.perf_counter()-t)*1000;run[0]=None;check()
  profile=pathlib.Path(session.end_profiling());check()
  nodes=collections.Counter(e.get('args',{}).get('provider') for e in json.loads(profile.read_text(encoding='utf-8')) if e.get('cat')=='Node' and e.get('args',{}).get('provider'))
  if not nodes.get(requested,0):raise RuntimeError('requested provider ran no nodes')
  profile.unlink();t=time.perf_counter();chosen,discarded=select_masks(logits,masks,w,h,a.score_threshold,check);post_ms=(time.perf_counter()-t)*1000
  items=[]
  for index,(item,alpha) in enumerate(chosen):
   check();assert alpha.shape==(h,w) and alpha.dtype==np.uint8
   data=alpha.tobytes(order='C');name=f'mask-{index:03d}.gray8';path=a.out_dir/name
   with path.open('xb') as f:f.write(data)
   item.update(file=name,coverage=float(np.count_nonzero(alpha)/alpha.size),sha256=hashlib.sha256(data).hexdigest(),bytes=len(data));items.append(item)
  check()
  # Input identity recheck prevents accepting a stale/replaced host frame.
  if digest(a.source_rgb,check)!=source_sha:raise RuntimeError('source changed during inference')
  manifest={'version':1,'width':w,'height':h,'source_width':source_size[0],'source_height':source_size[1],'backend':a.backend,'provider_nodes':dict(nodes),'model_sha256':SHA,'source_sha256':source_sha,'score_threshold':a.score_threshold,'mask_threshold':.5,'overlap_area_threshold':.8,'load_ms':load_ms,'inference_ms':infer_ms,'post_ms':post_ms,'elapsed_ms':(time.perf_counter()-start)*1000,'peak_rss_bytes_observed':peak[0] if proc else None,'discarded':discarded,'items':items}
  temp=a.out_dir/'manifest.json.part';temp.write_text(json.dumps(manifest,ensure_ascii=False,indent=2),encoding='utf-8');check();os.replace(temp,a.out_dir/'manifest.json')
  print(json.dumps({'ok':True,'items':len(items),'provider':requested,'nodes':nodes,'inference_ms':infer_ms},ensure_ascii=False),flush=True)
 finally:stop.set();monitor.join(timeout=.25)
if __name__=='__main__':
 try:main()
 except Cancelled as e:print(json.dumps({'ok':False,'cancelled':True,'error':str(e)}),file=sys.stderr);sys.exit(3)
 except Exception as e:print(json.dumps({'ok':False,'error':str(e)}),file=sys.stderr);sys.exit(1)