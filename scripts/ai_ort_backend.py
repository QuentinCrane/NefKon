"""Shared on-device ONNX backend; no automatic alternate model or provider retry."""
import json, os, hashlib, platform
from pathlib import Path
import onnxruntime as ort

def digest_file(path):
    sha = hashlib.sha256()
    with open(path, "rb") as stream:
        for chunk in iter(lambda: stream.read(256 * 1024), b""):
            sha.update(chunk)
    return sha.hexdigest()

def reflected_axis(size, core, halo):
    """Pad indices rather than the full sensor, exactly as NumPy would."""
    import numpy as np
    if size < 1:
        raise ValueError("empty sensor dimension")
    rounded = ((size + core - 1) // core) * core
    return np.pad(np.arange(size, dtype=np.intp),
                  (halo, rounded-size+halo), mode="reflect")

def reflected_tile(image, rows, columns):
    import numpy as np
    return np.ascontiguousarray(image[:, rows[:, None], columns][None, ...])

def write_mosaic_tile(mosaic, prediction, positions, y, x, cy, cx, halo):
    for plane, (dy, dx) in zip(prediction, positions):
        mosaic[2*y+dy:2*(y+cy)+dy:2, 2*x+dx:2*(x+cx)+dx:2] = plane[halo:halo+cy, halo:halo+cx]

def open_ai_session(model, provider, nonlocal_graph=False):
    available=ort.get_available_providers()
    if provider not in available:
        raise RuntimeError(f"requested {provider} unavailable; installed providers {available}. Configure a supported backend or select cpu.")
    settings=ort.SessionOptions()
    if nonlocal_graph:
        settings.graph_optimization_level=ort.GraphOptimizationLevel.ORT_DISABLE_ALL
    options={}
    if provider=="CUDAExecutionProvider":
        options={"cudnn_conv_algo_search":"HEURISTIC"}
        if nonlocal_graph:
            options.update(use_tf32="0",arena_extend_strategy="kSameAsRequested")
    elif provider=="CoreMLExecutionProvider":
        # Explicitly request MLProgram; actual device scheduling within CoreML is Apple's decision.
        options={"ModelFormat":"MLProgram","MLComputeUnits":os.environ.get("NEFKON_AI_COREML_UNITS","ALL"),"RequireStaticInputShapes":"0","AllowLowPrecisionAccumulationOnGPU":"0"}
        if options["MLComputeUnits"] not in ("ALL","CPUAndGPU","CPUAndNeuralEngine","CPUOnly"):
            raise ValueError("invalid CoreML compute units")
        # Use only a user-selected cache root; isolate every model/ORT/OS/EP setting combination.
        base=os.environ.get("NEFKON_AI_COREML_CACHE")
        if base:
            key=hashlib.sha256((digest_file(model)+ort.__version__+platform.platform()+json.dumps(options,sort_keys=True)).encode()).hexdigest()
            cache=Path(base)/key;cache.mkdir(parents=True,exist_ok=True);options["ModelCacheDirectory"]=str(cache)
        settings.enable_profiling=True
    elif provider!="CPUExecutionProvider":
        raise ValueError("unsupported AI provider")
    if os.environ.get("NEFKON_AI_PROFILE")=="1":settings.enable_profiling=True
    settings.profile_file_prefix=str(Path.cwd()/"nefkon-ort")
    session=ort.InferenceSession(str(model),sess_options=settings,providers=[(provider,options)])
    session.disable_fallback()
    if session.get_providers()[0]!=provider:
        raise RuntimeError(f"requested {provider} failed to initialize; got {session.get_providers()}")
    return session

def finish_ai_session(session,provider):
    # ORT graph-level CPU partitions are distinct from session fallback. Confirm
    # actual node events for CoreML, rather than claiming GPU/ANE from provider listing.
    report={"requested":provider,"registered":session.get_providers(),"ort_version":ort.__version__,"node_events_by_provider":{},"compute_units_requested":os.environ.get("NEFKON_AI_COREML_UNITS","ALL") if provider=="CoreMLExecutionProvider" else None}
    if provider=="CoreMLExecutionProvider" or os.environ.get("NEFKON_AI_PROFILE")=="1":
        profile=Path(session.end_profiling()); events=json.loads(profile.read_text(encoding="utf8")); counts={}
        for event in events:
            p=event.get("args",{}).get("provider")
            if p:counts[p]=counts.get(p,0)+1
        report["node_events_by_provider"]=counts
        if not counts.get(provider,0):
            raise RuntimeError(f"requested {provider} executed no profiled nodes; actual={counts}; use another backend")
    print("NEFKON_AI_BACKEND "+json.dumps(report,separators=(",",":")),flush=True)
