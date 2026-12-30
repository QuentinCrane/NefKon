"""Validate pinned local AI model artifacts; no downloads and no distribution."""
import argparse, hashlib, json, re, sys, tomllib
from pathlib import Path
root=Path(__file__).resolve().parents[1]
p=argparse.ArgumentParser();p.add_argument('--runtime-config',type=Path);p.add_argument('--probe-provider',choices=['cpu','cuda','coreml']);args=p.parse_args()
m=json.loads((root/'scripts/ai_model_manifest.json').read_text(encoding='utf-8'));assert m['schema_version']==1
rust=(root/'crates/core/src/render/bayer/ai.rs').read_text(encoding='utf-8');worker=(root/'scripts/z30_denoise.py').read_text(encoding='utf-8')
assert [x['id'] for x in m['models']]==[0,1,2]
config=tomllib.loads(args.runtime_config.read_text(encoding='utf-8')) if args.runtime_config else None
for x in m['models']:
    assert re.fullmatch('[0-9a-f]{64}',x['sha256']);assert x['sha256'] in rust+worker;assert x['bytes']>0 and x['license'] and not x['distribute']
    if 'external_code_sha256' in x:assert x['external_code_sha256'] in rust
    if config:
        for k,digest,length in [(x['model_key'],x['sha256'],x['bytes'])]+([(x['external_code_key'],x['external_code_sha256'],None)] if 'external_code_key' in x else []):
            if not config.get(k):print(f'SKIP unconfigured {k}');continue
            f=Path(config[k]);assert f.is_file(),f;assert length is None or f.stat().st_size==length,(f,'size mismatch');assert hashlib.sha256(f.read_bytes()).hexdigest()==digest,(f,'hash mismatch');print('PASS',k)
if args.probe_provider:
    import onnxruntime as ort
    expected={'cpu':'CPUExecutionProvider','cuda':'CUDAExecutionProvider','coreml':'CoreMLExecutionProvider'}[args.probe_provider]
    providers=ort.get_available_providers();print('available',providers,'requested',expected)
    if expected not in providers:raise SystemExit('requested provider is not installed')
    print('Provider installed; actual graph execution still requires ai-profile runtime proof.')
print('PASS model manifest and pinned source contracts')
