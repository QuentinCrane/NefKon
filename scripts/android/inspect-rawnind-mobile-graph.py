"""Read top-level ONNX nodes from already SHA-verified file, no extra package.
Uses only ONNX ModelProto.graph (7), GraphProto.node (1), NodeProto.op_type (4), domain(7)."""
from pathlib import Path
import hashlib, collections, json, sys
path=Path(sys.argv[1])
b=path.read_bytes()
assert hashlib.sha256(b).hexdigest()=="5111f19a66a9377002e2ff4ca87de8e3303085b33e6dc11746e42ce811bf6cc1"
def varint(s,i):
    value=0
    for shift in range(0,70,7):
        v=int(s[i]);i+=1;value|=(v&127)<<shift
        if v<128:return value,i
    raise ValueError("invalid varint")
def fields(s):
    i=0
    while i<len(s):
        key,i=varint(s,i);n,wire=key>>3,key&7
        if wire==0:value,i=varint(s,i)
        elif wire==1:value=s[i:i+8];i+=8
        elif wire==2:length,i=varint(s,i);value=s[i:i+length];i+=length
        elif wire==5:value=s[i:i+4];i+=4
        else:raise ValueError(f"unsupported wire type {wire}")
        assert i<=len(s)
        yield n,value
result=collections.Counter()
model=list(fields(memoryview(b)))
graph=next(v for n,v in model if n==7)
for n,node in fields(graph):
    if n==1:
        vals=dict(fields(node));name=bytes(vals[4]).decode();domain=bytes(vals.get(7,b"")).decode()
        result[f"{domain or 'ai.onnx'}::{name}"]+=1
opsets=[]
for n,v in model:
    if n==8:
        x=dict(fields(v));opsets.append({"domain":bytes(x.get(1,b"")).decode() or "ai.onnx","version":x[2]})
out={"nodes":sum(result.values()),"opset_import":opsets,"operators":dict(result)}
print(json.dumps(out,indent=2))
