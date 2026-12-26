"""Finding by meaning: a small model that knows many languages (multilingual-e5-small, MIT), in ONNX.

python meaning.py <folder with model.onnx and tokenizer.json> <entries>"""

import json
import resource
import sys
import time

t0 = time.perf_counter()
import numpy as np
import onnxruntime as ort
from tokenizers import Tokenizer

from data import FACTS, entries
from drive import middle, say, table

folder, count = sys.argv[1], int(sys.argv[2])
tok = Tokenizer.from_file(f"{folder}/tokenizer.json")
tok.enable_padding(pad_id=1, pad_token="<pad>")
tok.enable_truncation(512)
opt = ort.SessionOptions()
opt.intra_op_num_threads = 4 if count > 1000 else 2
model = ort.InferenceSession(f"{folder}/model.onnx", opt)
takes = {i.name for i in model.get_inputs()}


def vectors(texts):
    e = tok.encode_batch(texts)
    ids, mask = (np.array([getattr(x, a) for x in e], dtype=np.int64) for a in ("ids", "attention_mask"))
    given = {"input_ids": ids, "attention_mask": mask, "token_type_ids": np.zeros_like(ids)}
    out = model.run(None, {k: v for k, v in given.items() if k in takes})[0]
    v = (out * mask[..., None]).sum(1) / mask.sum(1, keepdims=True)
    return v / np.linalg.norm(v, axis=1, keepdims=True)


vectors(["query: a"])
ready = (time.perf_counter() - t0) * 1000
one = []
asked = []
for f in FACTS:
    t = time.perf_counter()
    asked.append(vectors([f"query: {f[3]}"])[0])
    one.append((time.perf_counter() - t) * 1000)
mb = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1e3
all_ = entries(count)
t = time.perf_counter()
known = np.concatenate([vectors([f"passage: {e['text']}" for e in all_[i : i + 32]]) for i in range(0, count, 32)]).astype(np.float32)
fill = time.perf_counter() - t
age = np.exp(-np.array([e["days"] for e in all_]) / 7)
place = {e["fact"]: i for i, e in enumerate(all_) if "fact" in e}
ranks = {
    "words": lambda s: s,
    "old": lambda s: np.where(s >= np.sort(s)[-24], s * np.maximum(age, 0.1), -1),
    "sum": lambda s: np.where(s >= np.sort(s)[-24], s + 0.35 * age, -1),
}
for name, rank in ranks.items():
    hits = [place[i] in np.argsort(-rank(known @ q), kind="stable")[:8] for i, q in enumerate(asked)]
    say("find", entries=count, asked="question", how="meaning", rank=name, first8=table(hits), missed=[i + 1 for i, h in enumerate(hits) if not h])
say("meaning", side="python", entries=count, start_ms=round(ready), one_text_ms=middle(one), mb_most=round(mb), all_entries_s=round(fill, 1), vectors_mb=round(known.nbytes / 1e6, 1))
