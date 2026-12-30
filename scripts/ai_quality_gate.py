"""Compare a candidate against frozen same-source benchmark results. Never auto-promotes a model."""
import argparse,csv,json,statistics,math
from pathlib import Path
p=argparse.ArgumentParser();p.add_argument('baseline',type=Path);p.add_argument('candidate',type=Path);p.add_argument('--baseline-model',required=True);p.add_argument('--candidate-model',required=True);p.add_argument('--min-psnr-delta',type=float,default=.1);p.add_argument('--max-chroma-increase',type=float,default=.01);p.add_argument('--max-edge-rmse-increase',type=float,default=.01);a=p.parse_args()
keys=('psnr_db','strong_edge_ratio','strong_edge_rmse','flat_chroma_rmse')
def read(path,name):
 result={}
 for row in csv.DictReader(path.open(encoding='utf-8-sig')):
  if row['model']!=name or row['amount']!='C-rawNIND100':continue
  if row['photo'] in result:raise ValueError('duplicate sample')
  values={k:float(row[k]) for k in keys}
  if not all(math.isfinite(v) for v in values.values()):raise ValueError('nonfinite score')
  result[row['photo']]=values
 return result
base=read(a.baseline,a.baseline_model);cand=read(a.candidate,a.candidate_model)
if len(base)<8 or base.keys()!=cand.keys():raise ValueError('requires same eight-or-more samples from validated same-source quality harness')
med=lambda d,k:statistics.median(x[k] for x in d.values())
metrics={k:{'baseline':med(base,k),'candidate':med(cand,k)} for k in keys};tests={'psnr_gain':metrics['psnr_db']['candidate']-metrics['psnr_db']['baseline']>=a.min_psnr_delta,'chroma_budget':metrics['flat_chroma_rmse']['candidate']<=metrics['flat_chroma_rmse']['baseline']*(1+a.max_chroma_increase),'edge_error_budget':metrics['strong_edge_rmse']['candidate']<=metrics['strong_edge_rmse']['baseline']*(1+a.max_edge_rmse_increase)}
print(json.dumps({'same_photo_names':len(base),'metrics':metrics,'synthetic_gates':tests,'status':'eligible_for_real_and_resource_review' if all(tests.values()) else 'hold_candidate','remaining_required':['verified source and control hashes from quality harness','real paired and held-out samples','matched residual noise and 100% visual checks','cross-platform provider execution and resource constraints','human review']},indent=2))
if not all(tests.values()):raise SystemExit(2)
