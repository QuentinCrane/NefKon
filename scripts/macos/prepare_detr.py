"""Specialize the pinned DETR mask head for a single, unpadded image."""
import hashlib
from pathlib import Path
import sys
import tempfile
import os

SELECTED_SHA = "50400e26ea62ccd94c4bf363813db3010f2b61ec7d44cfaaa2cda4ca2f9908ab"
SELECTED_SIZE = 172283417

SOURCE = "f41a80cd659d1ae2e4981f2423955d983d28657d747e965ddc980b7768042de1"


def specialize(data):
    if hashlib.sha256(data).hexdigest() != SOURCE:
        raise ValueError("unrecognized DETR source")
    import numpy as np
    import onnx
    from onnx import helper as h, numpy_helper

    model = onnx.load_model_from_string(data)
    graph = model.graph
    nodes = list(graph.node)
    attention = "/bbox_attention/Reshape_3_output_0"

    # The mask head is independent per query (convolution and GroupNorm).
    # Compute only potential winners. Leave margin below the host's 0.5
    # threshold and always retain query 0 for backends rejecting empty tensors.
    def constant(name, values, dtype=np.int64):
        graph.initializer.append(numpy_helper.from_array(np.asarray(values, dtype), name))
        return name

    def op(kind, inputs, result, **attrs):
        return h.make_node(kind, inputs, [result], name="nefkon/" + result, **attrs)

    one = constant("one", [1])
    subset = [
        op("Softmax", ["logits"], "scores", axis=2),
        op("ReduceMax", ["scores"], "score", axes=[2], keepdims=0),
        op("ArgMax", ["logits"], "label", axis=2, keepdims=0),
        op("Less", ["label", constant("background", 250)], "foreground"),
        op("Greater", ["score", constant("floor", .45, np.float32)], "possible"),
        op("And", ["foreground", "possible"], "hits"),
        op("Or", ["hits", constant("first", np.arange(100) == 0, np.bool_)], "keep"),
        op("NonZero", ["keep"], "pairs"),
        op("Gather", ["pairs", constant("query_axis", 1)], "query_ids", axis=0),
        op("Shape", ["query_ids"], "count"),
        op("Concat", [one, "count", one, one, one], "repeats", axis=0),
        op("Gather", [attention, "query_ids"], "selected_attention", axis=1),
    ]
    del graph.node[:]
    for node in nodes:
        if node.name == "/mask_head/Unsqueeze":
            graph.node.extend(subset)
        if node.name in ("Constant_2454", "/Constant_18"):
            continue
        for i, value in enumerate(node.input):
            node.input[i] = {
                attention: "selected_attention",
                "onnx::Tile_3919": "repeats",
                "/Constant_18_output_0": "count",
            }.get(value, value)
        graph.node.append(node)
    graph.output[2].CopyFrom(h.make_tensor_value_info("pred_masks", onnx.TensorProto.FLOAT, [1, "kept", "height", "width"]))
    graph.output.append(h.make_tensor_value_info("query_ids", onnx.TensorProto.INT64, ["kept"]))
    onnx.checker.check_model(model)
    return model.SerializeToString(deterministic=True)


def prepare(source):
    output = source.with_name("detr-selected.onnx")
    if output.exists():
        with output.open("rb") as f:
            if output.stat().st_size == SELECTED_SIZE and hashlib.file_digest(f, "sha256").hexdigest() == SELECTED_SHA:
                return
        raise ValueError(f"existing selected-query model failed verification: {output}")
    result = specialize(source.read_bytes())
    if len(result) != SELECTED_SIZE or hashlib.sha256(result).hexdigest() != SELECTED_SHA:
        raise ValueError("unexpected specialized model hash")
    with tempfile.TemporaryDirectory(dir=source.parent) as temp:
        staged = Path(temp) / "selected.onnx"
        staged.write_bytes(result)
        os.link(staged, output)


if __name__ == "__main__":
    prepare(Path(sys.argv[1]))
