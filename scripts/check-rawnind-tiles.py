#!/usr/bin/env python3
"""Exact offline RawNIND tile/dataflow regression. No weights or model runs."""
import argparse
import hashlib
import json
import tempfile
from pathlib import Path
from time import perf_counter
from types import SimpleNamespace

import numpy as np
from z30_denoise import restore


def reference_restore(session, path, overlap=384, allow_signed_gain=False, tile_gain=False, report=None):
    """Original full-mosaic/reflect-pad implementation, kept as test oracle."""
    w, h = map(int, np.fromfile(path, '<u4', 2))
    raw = np.fromfile(path, '<f4', offset=8).reshape(h, w)
    packed = raw.reshape(h//2, 2, w//2, 2).transpose(1, 3, 0, 2).reshape(4, h//2, w//2)
    stride, halo = 1024-overlap, overlap//2
    center_only = overlap >= 384
    def pad(n): return halo//2, (halo + (-n)%stride)//2
    tiles = np.pad(packed, [(0, 0), pad(h), pad(w)], mode='reflect')
    if center_only:
        rgb = np.empty((h, w, 3), np.float32)
    else:
        rgb = np.zeros((tiles.shape[1]*2, tiles.shape[2]*2, 3), np.float32)
        weight = np.zeros(rgb.shape[:2], np.float32)
        ramp = np.sin(np.linspace(0, np.pi/2, overlap, dtype=np.float32))**2
        axis = np.ones(1024, np.float32)
        axis[:overlap], axis[-overlap:] = ramp, ramp[::-1]
        window = np.outer(axis, axis)
    count = 0
    total = ((h+stride-1)//stride)*((w+stride-1)//stride)
    if report is not None: report(0,total)
    for y in range(0,h,stride):
        for x in range(0,w,stride):
            tile = np.ascontiguousarray(tiles[None,:,y//2:y//2+512,x//2:x//2+512])
            out = session.run(None, {'raw': tile})[0][0].transpose(1,2,0)
            count += 1
            if tile_gain:
                anchor = tile.mean(dtype=np.float64)
                pred = (out.mean(dtype=np.float64)*3+out[:,:,1].mean(dtype=np.float64))/4
                if not np.isfinite(pred) or abs(pred)<1e-12 or not np.isfinite(out).all(): raise ValueError('invalid tile gain')
                out *= anchor/pred
            if center_only:
                rh,rw=min(stride,h-y),min(stride,w-x)
                rgb[y:y+rh,x:x+rw]=out[halo:halo+rh,halo:halo+rw]
            else:
                rgb[y:y+1024,x:x+1024]+=out*window[:,:,None]
                weight[y:y+1024,x:x+1024]+=window
            if report is not None: report(count,total)
    if not center_only:
        roi=np.s_[halo:h+halo,halo:w+halo]
        rgb=rgb[roi]
        rgb/=weight[roi][:,:,None]
    mean=(rgb.mean(dtype=np.float64)*3+rgb[:,:,1].mean(dtype=np.float64))/4
    if not np.isfinite(mean) or abs(mean)<1e-12 or (mean<0 and not allow_signed_gain) or not np.isfinite(rgb).all(): raise ValueError('invalid model output')
    gain=raw.mean(dtype=np.float64)/mean
    rgb*=gain
    return rgb,dict(width=w,height=h,tiles=count,gain=gain)


class FakeSession:
    """Record every contiguous exact input; deterministic output depends on all CFA planes."""
    def __init__(self, fast=False, signed=False, hash_tiles=False):
        self.hashes=[]
        self.fast=fast
        self.signed=signed
        self.hash_tiles=hash_tiles
        self.static=np.ones((1,3,1024,1024),np.float32)*0.42 if fast else None
    def get_inputs(self): return [SimpleNamespace(name='raw')]
    def run(self, _, feeds):
        tile=feeds['raw']
        assert tile.shape==(1,4,512,512) and tile.dtype==np.dtype('<f4') and tile.flags.c_contiguous
        if not self.fast or self.hash_tiles:
            self.hashes.append(hashlib.sha256(memoryview(tile).cast('B')).hexdigest())
        if self.fast:
            return [self.static]
        q=tile[0]
        out=np.empty((1,3,1024,1024),np.float32)
        channels=(q[0], (q[1]+q[2])*np.float32(0.5), q[3])
        for c, plane in enumerate(channels):
            for dy in (0,1):
                for dx in (0,1): out[0,c,dy::2,dx::2]=plane + np.float32((dy*2+dx)*0.001+0.02)
        if self.signed: out *= -1
        return [out]


def sensor(path,w,h):
    # Bounded setup memory. Every location/channel has a distinct exact value.
    with path.open('wb') as out:
        np.asarray([w,h],'<u4').tofile(out)
        for y in range(0,h,64):
            pos=np.arange(y*w,min(y+64,h)*w,dtype=np.uint32)
            data=((pos*2654435761 % 65521).astype(np.float32)/65536 + np.float32(0.001)).astype('<f4')
            data.tofile(out)


def regress(root):
    path=root/'sensor.bin'
    # Tiny reflects across multiple periods, one boundary, non-divisible
    # dimensions, exact stride, portrait, and interior tiles all covered.
    cases=[(4,4,384,False,False),(4,10,448,False,False),
           (640,640,384,True,False),(576,1152,448,False,True),
           (1282,646,384,False,False),(648,1282,448,True,False),
           (2048,1400,384,False,False),(770,654,64,False,False),
           (1026,706,128,False,False)]
    total=0
    for w,h,o,tile_gain,signed in cases:
        sensor(path,w,h); source=hashlib.sha256(path.read_bytes()).digest(); a,b=FakeSession(signed=signed),FakeSession(signed=signed); pa,pb=[],[]
        old,oi=reference_restore(a,path,o,signed,tile_gain,report=lambda n,t:pa.append((n,t)))
        new,ni=restore(b,path,o,signed,tile_gain,report=lambda n,t:pb.append((n,t)))
        assert a.hashes==b.hashes and pa==pb
        assert new.shape==old.shape and new.dtype==old.dtype and new.tobytes()==old.tobytes()
        assert all(oi[k]==ni[k] for k in ('width','height','tiles','gain'))
        assert hashlib.sha256(path.read_bytes()).digest()==source
        total+=len(a.hashes); print(f'{w}x{h} overlap={o} tile_gain={tile_gain} signed={signed}: {len(a.hashes)} tile byte-identical + output/gain/progress exact')
    for w,h in [(3,4),(5,6),(6,7)]:
        sensor(path,w,h)
        try: restore(FakeSession(),path)
        except ValueError: pass
        else: raise AssertionError('odd/too-small crop accepted')
    sensor(path,1282,646); s=FakeSession(); events=[]
    class Cancelled(Exception): pass
    def stop(n,total):
        events.append((n,total))
        if n==1: raise Cancelled()
    try: restore(s,path,384,report=stop)
    except Cancelled: pass
    else: raise AssertionError('cancel callback ignored')
    assert len(s.hashes)==1 and events==[(0,6),(1,6)]
    print(f'PASS {len(cases)} exact cases, {total} tiles, odd crop rejection and propagated cancellation')


def benchmark(root, variant):
    path=root/'sensor.bin'; sensor(path,5568,3712)
    s=FakeSession(fast=True)
    fn=reference_restore if variant=='old' else restore
    start=perf_counter(); rgb,info=fn(s,path,384); elapsed=(perf_counter()-start)*1000
    try:
        import resource
        rss=resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    except ImportError:
        rss=None
    # OS reports bytes on Darwin, KiB on Linux; retain raw value for comparison.
    print(f'{variant} full Z30 synthetic sensor + constant synchronous fake ORT, {info["tiles"]} tiles host_ms={elapsed:.3f} peak_rss_raw={rss} gain={info["gain"]!r}; output_shape={rgb.shape}')


def full_exact(root, variant):
    """Run on 54 full Z30-sized synthetic tiles in separate processes.

    Compare the canonical JSON from old and new, not process RSS/timing.
    The small cases above exercise a tile-dependent fake output as well.
    """
    path=root/'sensor.bin'; sensor(path,5568,3712)
    s=FakeSession(fast=True,hash_tiles=True); events=[]
    fn=reference_restore if variant=='old' else restore
    rgb,info=fn(s,path,384,report=lambda n,t:events.append((n,t)))
    source=hashlib.sha256()
    with path.open('rb') as f:
        for chunk in iter(lambda:f.read(256*1024),b''): source.update(chunk)
    print(json.dumps({'source':source.hexdigest(),'shape':list(rgb.shape),
        'tiles':s.hashes,'progress':events,'gain':float(info['gain']),
        'output':hashlib.sha256(memoryview(rgb).cast('B')).hexdigest()},sort_keys=True))


if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--benchmark',choices=('old','new'))
    p.add_argument('--full-exact',choices=('old','new'))
    args=p.parse_args()
    with tempfile.TemporaryDirectory(prefix='nefkon-raw-tile-') as root:
        root=Path(root)
        if args.benchmark: benchmark(root,args.benchmark)
        elif args.full_exact: full_exact(root,args.full_exact)
        else: regress(root)
