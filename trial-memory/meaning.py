"""Finding by meaning: a small model that knows many languages (multilingual-e5-small, MIT), in ONNX.

python meaning.py <folder with model.onnx and tokenizer.json> <entries> [<the Rust side>]
Each entry and each question is put before the model as it was trained: e5 wants a word in front."""

import json
import resource
import sys
import tempfile
import time

t0 = time.perf_counter()
import numpy as np
import onnxruntime as ort
from tokenizers import Tokenizer

from data import FACTS, entries
from drive import Side, loaded, middle, say, table

folder, count = sys.argv[1], int(sys.argv[2])
name = folder.rstrip('/').split('/')[-1]
Q, E = ("query: ", "passage: ") if name.startswith("e5") else ("", "")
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
    asked.append(vectors([Q + f[3]])[0])
    one.append((time.perf_counter() - t) * 1000)
mb = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1e3
all_ = entries(count)
t = time.perf_counter()
known = np.concatenate([vectors([E + e["text"] for e in all_[i : i + 32]]) for i in range(0, count, 32)]).astype(np.float32)
fill = time.perf_counter() - t
age = np.exp(-np.array([e["days"] for e in all_]) / 7)
place = {e["fact"]: i for i, e in enumerate(all_) if "fact" in e}
# Without the others: does it know which of the 36 facts is meant? A look at the model itself.
facts = known[[place[i] for i in range(len(FACTS))]]
best = [int(np.argmax(facts @ q)) == i for i, q in enumerate(asked)]
say("find", entries=len(FACTS), asked="question", how=name, rank="the very first", first8=table(best), missed=[i + 1 for i, h in enumerate(best) if not h])
ranks = {
    "words": lambda s: s,
    "old": lambda s: np.where(s >= np.sort(s)[-24], s * np.maximum(age, 0.1), -1),
    "sum": lambda s: np.where(s >= np.sort(s)[-24], s + 0.35 * age, -1),
}
for by, rank in ranks.items():
    hits = [place[i] in np.argsort(-rank(known @ q), kind="stable")[:8] for i, q in enumerate(asked)]
    say("find", entries=count, asked="question", how=name, rank=by, first8=table(hits), missed=[i + 1 for i, h in enumerate(hits) if not h])
say("meaning", side="python", model=name, entries=count, start_ms=round(ready), one_text_ms=middle(one), mb_most=round(mb), all_entries_s=round(fill, 1), vectors_mb=round(known.nbytes / 1e6, 1))
if len(sys.argv) > 3:
    # Both together: the places in the two lists count, as in persona.recall.fusion.
    ids = [e["id"] for e in all_]
    with tempfile.TemporaryDirectory() as d:
        file, _ = loaded([sys.argv[3]], count, d)
        side, hits = Side([sys.argv[3]], file), []
        for i, q in enumerate(asked):
            score = {}
            for one_list in (side.ask(op="recall", text=FACTS[i][3], rank="words", k=24)[0]["ids"], [ids[n] for n in np.argsort(-(known @ q), kind="stable")[:24]]):
                for n, id_ in enumerate(one_list):
                    score[id_] = score.get(id_, 0) + 1 / (61 + n)
            hits.append(ids[place[i]] in sorted(score, key=lambda x: -score[x])[:8])
        side.end()
    say("find", entries=count, asked="question", how=f"{name} and stems", rank="words", first8=table(hits), missed=[i + 1 for i, h in enumerate(hits) if not h])
