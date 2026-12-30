"""Converts the published ONNX models into the compact files that are shipped.

    python -I convert.py dpdfnet dpdfnet8_48khz_hr.onnx dpdfnet8.bin
    python -I convert.py voxlock voxlock_attunz_a35 voxlock-a35.bin
    python -I convert.py wespeaker voxceleb_ECAPA512_LM.onnx ecapa.bin

The numbers are only renamed, put into another order and rounded: to half
precision, and to bytes in the networks that only look at a voice and put no sound
out. A file is a sequence of named tensors, see src/nn/weights.rs.
"""

import struct
import sys

import numpy as np
import onnx
from onnx import numpy_helper


class Graph:
    def __init__(self, path):
        self.model = onnx.load(path)
        graph = self.model.graph
        self.init = {i.name: numpy_helper.to_array(i) for i in graph.initializer}
        self.nodes = {o: n for n in graph.node for o in n.output if o}
        self.meta = {p.key: p.value for p in self.model.metadata_props}
        for n in graph.node:
            if n.op_type == "Constant":
                self.init[n.output[0]] = numpy_helper.to_array(n.attribute[0].t)

    def weights(self, output):
        """The stored inputs of the node that computes `output`, in order."""
        return [self.init[i] for i in self.nodes[output].input if i in self.init]


def write(path, tensors, coarse=()):
    """Large tensors whose names start with one of `coarse` are stored as bytes."""
    file = bytearray(struct.pack("<I", len(tensors)))
    for name, x in tensors.items():
        x = np.asarray(x, np.float32)
        assert np.isfinite(x.astype("<f2")).all(), name
        file += struct.pack("<B", len(name)) + name.encode() + struct.pack("<B", x.ndim)
        file += struct.pack(f"<{x.ndim}I", *x.shape)
        if name.startswith(tuple(coarse)) and x.size > 4096:
            rows = x.reshape(-1, x.shape[-1])
            factor = np.maximum(np.abs(rows).max(1), 1e-12) / 127
            file += b"\x01" + factor.astype("<f4").tobytes()
            file += np.rint(rows / factor[:, None]).astype(np.int8).tobytes()
        else:
            file += b"\x00" + x.astype("<f2").tobytes()
    with open(path, "wb") as f:
        f.write(file)
    print(path, len(tensors), "tensors", len(file), "bytes")


def dpdfnet(path):
    g = Graph(path)
    out = {}

    def conv(name, node):
        """A convolution as a linear layer: outputs x (channels, time, frequency)."""
        w, *b = g.weights(f"/model/{node}/Conv_output_0")
        out[name + ".w"] = w.reshape(len(w), -1)
        if b:
            out[name + ".b"] = b[0]

    def depthwise(name, node):
        (w,) = g.weights(f"/model/{node}/Conv_output_0")
        out[name] = w.reshape(len(w), -1).T

    def scale(name, node):
        w, b = g.weights(f"/model/{node}/Conv_output_0")
        out[name + ".w"], out[name + ".b"] = w.reshape(-1), b

    def grouped(name, node):
        (w,) = [x for x in g.weights(f"/model/{node}/MatMul_output_0") if x.dtype == np.float32]
        (b,) = [x for x in g.weights(f"/model/{node}/Add_output_0") if x.dtype == np.float32]
        out[name + ".w"], out[name + ".b"] = w, b.reshape(-1)

    def gru(name, node):
        wx, bx = g.weights(f"/model/{node}/grucell/Gemm_output_0")
        wh, bh = g.weights(f"/model/{node}/grucell/Gemm_1_output_0")
        out.update({f"{name}.x.w": wx, f"{name}.x.b": bx, f"{name}.h.w": wh, f"{name}.h.b": bh})

    def bigru(name, node):
        """ONNX orders the gates update, reset, new; the cells above reset first."""
        w, r, b = [x for x in g.weights(f"/model/{node}/GRU_output_0") if x.dtype == np.float32][:3]
        h = w.shape[1] // 3
        order = np.r_[h : 2 * h, 0:h, 2 * h : 3 * h]
        for d, way in enumerate("fb"):
            out[f"{name}.{way}.x.w"], out[f"{name}.{way}.x.b"] = w[d][order], b[d][: 3 * h][order]
            out[f"{name}.{way}.h.w"], out[f"{name}.{way}.h.b"] = r[d][order], b[d][3 * h :][order]

    def norm(name, node):
        out[name + ".w"], out[name + ".b"] = g.weights(f"/model/{node}/LayerNormalization_output_0")

    floats = lambda key: np.array([float(x) for x in g.meta[key].split(",")], np.float32)
    # Decibels need more than half precision: split into two parts.
    level = floats("erb_norm_init")
    out["level.start"] = np.stack([level.astype(np.float16), level - level.astype(np.float16)])
    out["level.scale"] = 1 / g.init["/model/erb_norm/Constant_8_output_0"].reshape(-1)
    # Small numbers would lose precision as well.
    out["spectrum.start"] = np.sqrt(floats("spec_norm_init"))

    conv("erb0", "enc/erb_conv0/erb_conv0.1")
    for i in (1, 2, 3):
        depthwise(f"erb{i}.d", f"enc/erb_conv{i}/erb_conv{i}.0")
        conv(f"erb{i}", f"enc/erb_conv{i}/erb_conv{i}.1")
    conv("df0.re", "enc/df_conv0/df_conv0.1/convs.0")
    conv("df0.im", "enc/df_conv0/df_conv0.1/convs.1")
    conv("df0", "enc/df_conv0/df_conv0.2")
    depthwise("df1.d", "enc/df_conv1/df_conv1.0")
    conv("df1", "enc/df_conv1/df_conv1.1")
    for branch in ("erb", "df"):
        block = 0
        while f"/model/enc/dprnn_{branch}/blocks.{block}/fc_inter/Gemm_output_0" in g.nodes:
            node, name = f"enc/dprnn_{branch}/blocks.{block}", f"{branch}.{block}"
            bigru(f"{name}.intra", f"{node}/intra_gru")
            (w,) = g.weights(f"/model/{node}/fc_intra/MatMul_output_0")
            (b,) = g.weights(f"/model/{node}/fc_intra/Add_output_0")
            out[f"{name}.intra_fc.w"], out[f"{name}.intra_fc.b"] = w.T, b
            norm(f"{name}.intra_norm", f"{node}/ln_intra")
            gru(f"{name}.inter", f"{node}/inter_gru")
            out[f"{name}.inter_fc.w"], out[f"{name}.inter_fc.b"] = g.weights(f"/model/{node}/fc_inter/Gemm_output_0")
            norm(f"{name}.inter_norm", f"{node}/ln_inter")
            block += 1
    grouped("df_embed", "enc/df_fc_emb/df_fc_emb.0")
    grouped("erb_embed", "enc/erb_fc_emb/erb_fc_emb.0")
    grouped("embed.in", "enc/emb_gru/linear_in/linear_in.0")
    gru("embed.gru", "enc/emb_gru/gru.0")
    grouped("embed.out", "enc/emb_gru/linear_out/linear_out.0")
    grouped("mask.in", "erb_dec/emb_gru/linear_in/linear_in.0")
    gru("mask.gru0", "erb_dec/emb_gru/gru.0")
    gru("mask.gru1", "erb_dec/emb_gru/gru.1")
    grouped("mask.out", "erb_dec/emb_gru/linear_out/linear_out.0")
    grouped("mask.spread", "erb_dec/erb_fc_emb/erb_fc_emb.0")
    for i, factor in ((3, 2), (2, 2), (1, 3)):
        scale(f"mask.skip{i}", f"erb_dec/conv{i}p/conv{i}p.0")
        for part in range(factor):
            depthwise(f"mask.up{i}.d{part}", f"erb_dec/convt{i}/convt{i}.0/convs.{part}")
        conv(f"mask.up{i}", f"erb_dec/convt{i}/convt{i}.1")
    scale("mask.skip0", "erb_dec/conv0p/conv0p.0")
    w, b = g.weights("/model/erb_dec/conv0_out/conv0_out.0/Conv_output_0")
    # Rows of three neighbouring frequencies with all channels each.
    out["mask.last.w"], out["mask.last.b"] = w.reshape(64, 3).T.reshape(1, -1), b
    grouped("filter.in", "df_dec/df_gru/linear_in/linear_in.0")
    gru("filter.gru0", "df_dec/df_gru/gru.0")
    gru("filter.gru1", "df_dec/df_gru/gru.1")
    grouped("filter.skip", "df_dec/df_skip")
    grouped("filter.out", "df_dec/df_out/df_out.0")
    # Five frames of 32 channels each: outputs x (time, channel).
    for i in (0, 1):
        (w,) = g.weights(f"/model/df_dec/df_convp/df_convp.1/convs.{i}/Conv_output_0")
        out[f"filter.path{i}.w"] = w.reshape(5, 32, 5).transpose(0, 2, 1).reshape(5, -1)
    conv("filter.path", "df_dec/df_convp/df_convp.2")
    return out


def batch_norm(g, name):
    weight, bias, mean, var = (g[f"{name}.{k}"] for k in ("weight", "bias", "running_mean", "running_var"))
    scale = weight / np.sqrt(var + 1e-5)
    return scale, bias - mean * scale


def ecapa(g, prefix):
    out = {}

    def convolution(name, conv, bn):
        w = g[f"{prefix}{conv}.weight"]
        out[f"{name}.w"] = w.transpose(0, 2, 1).reshape(len(w), -1)
        out[f"{name}.b"] = g[f"{prefix}{conv}.bias"]
        out[f"{name}.kernel"] = np.zeros((w.shape[2], 0))
        out[f"{name}.scale"], out[f"{name}.shift"] = batch_norm(g, prefix + bn)

    convolution("first", "layer1.conv", "layer1.bn")
    for i in range(3):
        block = f"layer{i + 2}.se_res2block"
        convolution(f"block{i}.enter", f"{block}.0.conv", f"{block}.0.bn")
        for part in range(7):
            convolution(f"block{i}.part{part}", f"{block}.1.convs.{part}", f"{block}.1.bns.{part}")
        convolution(f"block{i}.leave", f"{block}.2.conv", f"{block}.2.bn")
        for name, linear in (("squeeze", "linear1"), ("expand", "linear2")):
            out[f"block{i}.{name}.w"] = g[f"{prefix}{block}.3.{linear}.weight"]
            out[f"block{i}.{name}.b"] = g[f"{prefix}{block}.3.{linear}.bias"]
    return out


def wespeaker(path):
    g = Graph(path).init
    out = ecapa(g, "model.")
    for name, source in (("join", "conv"), ("attention0", "pool.linear1"), ("attention1", "pool.linear2")):
        out[f"{name}.w"], out[f"{name}.b"] = g[f"model.{source}.weight"][..., 0], g[f"model.{source}.bias"]
    scale, shift = batch_norm(g, "model.bn")
    w = g["model.linear.weight"]
    out["out.w"] = w * scale
    out["out.b"] = g["model.linear.bias"] + w @ shift - g["mean_vec"]
    return out


def voxlock(folder):
    out = {}
    g = Graph(f"{folder}/chunk.onnx").init

    def norm(name, weight, bias):
        out[name + ".w"], out[name + ".b"] = weight, bias

    def lstm(name, w, r, b):
        out[name + ".w"], out[name + ".b"] = np.concatenate([w, r], 1), b[:512] + b[512:]

    for i in range(5):
        out[f"band{i}.w"], out[f"band{i}.b"] = g[f"in_w{i}"], g[f"in_c{i}"][..., 0]
        norm(f"band{i}.norm", g[f"in_g{i}"][..., 0], g[f"in_b{i}"][..., 0])
    out["query.w"], out["query.b"] = g["onnx::MatMul_2952"].T, g["bq"]
    out["fuse.w"], out["fuse.b"] = g["onnx::MatMul_2962"].T, g["bo"]
    for i in range(4):
        part = f"t.sep_model.separator.separation.{i}."
        # The exporter numbered its own tensors, with the same distance in all layers.
        auto = lambda kind, n: g[f"onnx::{kind}_{n + 77 * i}"]
        norm(f"layer{i}.time_norm", g[part + "band_rnn.norm.weight"], g[part + "band_rnn.norm.bias"])
        lstm(f"layer{i}.time", auto("LSTM", 2988)[0], auto("LSTM", 2989)[0], auto("LSTM", 2990)[0])
        out[f"layer{i}.time_fc.w"] = auto("MatMul", 2991).T
        out[f"layer{i}.time_fc.b"] = g[part + "band_rnn.proj.bias"]
        norm(f"layer{i}.band_norm", auto("Mul", 2992)[:, 0], auto("Add", 2993)[:, 0])
        for d, way in enumerate("fb"):
            lstm(f"layer{i}.band.{way}", auto("LSTM", 3037)[d], auto("LSTM", 3038)[d], auto("LSTM", 3036)[d])
        out[f"layer{i}.band_fc.w"] = g[part + "band_comm.proj.weight"]
        out[f"layer{i}.band_fc.b"] = g[part + "band_comm.proj.bias"]
    norm("mask.norm", g["mk_g"][..., 0], g["mk_b"][..., 0])
    out["mask.1.w"], out["mask.1.b"] = g["mk_w1"], g["mk_c1"][..., 0]
    out["mask.2.w"], out["mask.2.b"] = g["mk_w3"], g["mk_c3"][..., 0]
    # The original scales its output in the inverse transform and once more in the
    # runtime. Here the gains do it, so that the spectra can be compared directly.
    scale = -0.5 * g["istft.br"][0].max() * 512
    for i in range(5):
        w, b = g[f"mk_w5_{i}"].copy(), g[f"mk_c5_{i}"][..., 0].copy()
        values = w.shape[1] // 2
        w[:, :values] *= scale
        b[:, :values] *= scale
        out[f"mask.3.{i}.w"], out[f"mask.3.{i}.b"] = w, b

    g = Graph(f"{folder}/enroll.onnx").init
    out.update(ecapa(g, "spk."))
    out["voice.band.w"] = g["onnx::MatMul_578"].transpose(0, 2, 1)
    out["voice.band.b"] = g["lb"][:, 0]
    out["voice.kv.w"], out["voice.kv.b"] = g["onnx::MatMul_579"].T, g["bkv"]
    return out


def main():
    kind, source, target = sys.argv[1:4]
    if kind == "dpdfnet":
        write(target, dpdfnet(source))
    elif kind == "voxlock":
        write(target, voxlock(source), coarse=("block", "voice"))
    elif kind == "wespeaker":
        write(target, wespeaker(source), coarse=("block", "join"))
    else:
        sys.exit(f"unknown kind {kind}")


if __name__ == "__main__":
    main()
