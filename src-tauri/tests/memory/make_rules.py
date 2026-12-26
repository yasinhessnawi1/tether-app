"""Asks persona-core's own stores what becomes of each step below, and writes it down in rules.json.
Tether's memory (src/persona/memory/rules.rs) has to come to the same outcomes.

    python make_rules.py <src of persona-core>          compares with rules.json
    python make_rules.py <src of persona-core> write    writes it anew, after a change of its rules

It needs persona-core as it is in its repository, and the nine packages that loads. What lies below
the stores is a table in memory; the rules are theirs."""

import json
import sys
from datetime import UTC, datetime, timedelta
from pathlib import Path
from types import ModuleType

sys.path.insert(0, sys.argv[1])
sys.dont_write_bytecode = True
# The sum of a recall is a file of its own. The package around it also loads the graph and a counter of
# tokens, with libraries nobody uses here, so the file is taken without them.
import persona  # noqa: E402
from pydantic import BaseModel  # noqa: E402

recall = ModuleType("persona.recall")
recall.__path__ = [str(Path(persona.__file__).parent / "recall")]
graph, nodes = ModuleType("persona.graph"), ModuleType("persona.graph.models")
graph.__path__ = []
nodes.ConceptNode = type("ConceptNode", (BaseModel,), {})
sys.modules |= {m.__name__: m for m in (recall, graph, nodes)}

from persona.audit import MemoryAuditLogger  # noqa: E402
from persona.errors import ChainConflictError, PersonaError  # noqa: E402
from persona.recall.config import RecallSettings  # noqa: E402
from persona.recall.models import RecallCandidate, RecallSource  # noqa: E402
from persona.recall.scoring import apply_composite_score  # noqa: E402
from persona.schema.chunks import ChunkProvenance, PersonaChunk, WriteSource  # noqa: E402
from persona.stores.episodic import EpisodicStore  # noqa: E402
from persona.stores.lifecycle import EpisodicSettings, retention  # noqa: E402
from persona.stores.self_facts import SelfFactsStore  # noqa: E402
from persona.stores.worldview import WorldviewStore  # noqa: E402

HERE = Path(__file__).parent
SOURCE = {"system": WriteSource.SYSTEM, "user": WriteSource.USER, "self": WriteSource.PERSONA_SELF}
NOW = datetime(2026, 1, 1, tzinfo=UTC)

# ---------------------------------------------------------------- the steps


def W(id, text, **k):  # noqa: N802
    return {"do": "write", "id": id, "text": text, **k}


def do(what, **k):
    return {"do": what, **k}


def case(name, store, *steps):
    return {"name": name, "store": store, "steps": list(steps)}


SURE = {"confidence": "0.9"}
THREE = (W("a", "one"), W("a", "two"), W("a", "three"))
GONE = "never-written"
CASES = [
    # who may write what
    *[
        {"name": f"{store}-{source}-{'force' if force else 'plain'}-{n}", "store": store, "steps": [W("a", "x", source=source, force=force, reason=reason, meta=meta)]}
        for store in ("self_facts", "worldview", "episodic")
        for source in ("user", "system", "self")
        for force in (False, True)
        for n, (reason, meta) in enumerate([(None, {}), ("  ", SURE), ("seen twice", SURE), ("seen twice", {"confidence": "0.79"}), ("seen twice", {"confidence": "0.8"}), ("seen twice", {"confidence": "much"}), ("seen twice", {"epistemic": "belief"}), ("seen twice", {"epistemic": " "})])
    ],
    # versions
    case("versions", "self_facts", W("a", "one"), W("a", "two", by="owner"), W("b", "other"), W("c", "three", of="a", reason="again"), do("history", of="a"), W("a", "three", of="a")),
    case(
        "back", "self_facts",
        W("a", "short", meta={"conversation_id": "c1", "session_id": "s1", "confidence": "0.9", "kind": "tone"}), W("a", "long"),
        do("rollback", of="a", to=1, by="owner"), do("rollback", of="a", to=9), do("rollback", of="zz", to=1),
        do("rollback", of="a", to=2, source="self"), do("rollback", of="a", to=2, source="self", force=True), do("rollback", of="a", to=2, source="self", force=True, reason="the owner said so"),
        do("rollback", of="a", to=1, source="self", force=True, reason="the owner said so"), do("history", of="a"),
    ),
    case("back-worldview", "worldview", W("a", "x", meta={"epistemic": "belief"}), W("a", "y"), do("rollback", of="a", to=1, source="self", force=True, reason="r"), do("rollback", of="a", to=2, source="self", force=True, reason="r"), do("rollback", of="a", to=1, source="system")),
    # forgetting takes every version, asked for by any of them
    case("forget-newest", "self_facts", W("a", "secret"), W("a", "less secret"), W("b", "stays"), do("forget", which=[["a", 2]]), do("history", of="a"), do("rollback", of="a", to=1), W("a", "new life")),
    case("forget-oldest", "episodic", W("a", "secret"), W("a", "less secret"), do("forget", which=[["a", 1]])),
    case("forget-nothing", "episodic", W("a", "x"), do("forget", which=[])),
    # a turn that is saved twice
    case("once", "episodic", do("once", id="t-1", text="hello", by="turn"), do("once", id="t-1", text="hello", by="turn"), do("once", id="t-2", text="you", source="self", by="turn")),
    case("recalled", "episodic", W("a", "x"), W("b", "y"), do("reinforce", ids=["a", "nobody"]), do("reinforce", ids=["a"])),
    # the fingerprint is made from Python's way to write a list down
    case(
        "fingerprint", "episodic",
        W("a", "Blåbær på brygga"), W("b", "x", meta={"task": "it's", "domain": 'say "hi"', "status": "it's \"both\"", "tool": "a\\b\n\tc", "section": "æøå – … 漢 🙂", "page": "\u00a0\u200b\x7f\u0001"}),
        W("c", "line\nline", meta={"b": "2", "a": "1", "B": "3", "é": "4"}),
    ),
    # its test_versioned_store_integrity
    case("two-updates-at-once", "self_facts", W("a", "tea"), do("batch", all=[{"id": "a", "text": "coffee"}, {"id": "a", "text": "water"}]), do("history", of="a"), do("current")),
    case("a-new-chain-and-its-update-at-once", "self_facts", do("batch", all=[{"id": "a", "text": "tea"}, {"id": "a", "text": "coffee"}, {"id": "b", "text": "other"}]), do("history", of="a"), do("current")),
    case("one-of-a-batch-may-not", "self_facts", do("batch", source="self", force=True, reason="r", all=[{"id": "a", "text": "x", "meta": SURE}, {"id": "b", "text": "y"}]), do("current")),
    case("an-empty-batch", "episodic", do("batch", all=[]), do("current")),
    case("ids-of-the-caller-stay", "self_facts", W("a", "v1"), W("a2", "v2", of="a"), W("a3", "v3", of="a"), do("history", of="a"), do("current")),
    case("edited-often", "self_facts", *[W("a", f"v{n}") for n in range(1, 9)], W("b", "other"), do("current"), do("history", of="a")),
    case("the-same-words-again", "episodic", W("a", "x"), W("a", "x"), W("a", "x"), do("history", of="a")),
    # its test_forget_whole_chain
    case("forget-by-any-version", "self_facts", *THREE, W("b", "stays"), do("forget", which=[["a", 2]]), do("current"), do("history", of="a"), do("history", of="b")),
    case("forget-two-and-one-that-is-not-there", "episodic", W("a", "x"), W("b", "y"), W("b", "z"), W("c", "stays"), do("forget", which=[["a", 1], ["b", 1]], ids=["nobody"]), do("current")),
    case("forget-one-that-is-not-there", "episodic", W("a", "x"), do("forget", which=[], ids=["nobody"]), do("current")),
    case("forgotten-does-not-come-back", "worldview", W("a", "x"), W("a", "y"), do("forget", which=[["a", 1], ["a", 2]]), do("rollback", of="a", to=1), do("rollback", of="a", to=2), do("current")),
    # its test_chain_repair. Two that are both current cannot be here: the table refuses them.
    case("sound", "self_facts", *THREE, do("repair"), do("history", of="a")),
    case("points-nowhere", "self_facts", W("a", "one"), do("link", which=["a", 1], to=GONE), do("current"), do("history", of="a"), do("rollback", of="a", to=1), do("repair"), do("repair"), do("history", of="a"), do("current")),
    case("points-nowhere-and-went-on", "self_facts", *THREE, do("link", which=["a", 1], to=GONE), do("current"), do("history", of="a"), do("repair"), do("history", of="a")),
    case("one-is-missing", "self_facts", *THREE, do("lose", which=["a", 2]), do("current"), do("history", of="a"), do("rollback", of="a", to=1), do("repair"), do("history", of="a")),
    case("the-first-is-missing", "self_facts", *THREE, do("lose", which=["a", 1]), do("history", of="a"), do("repair"), do("current")),
    case("the-newest-is-missing", "self_facts", *THREE, do("lose", which=["a", 3]), do("current"), do("history", of="a"), do("repair"), do("history", of="a"), do("current")),
    case("crossed", "self_facts", *THREE, do("link", which=["a", 1], to=["a", 3]), do("current"), do("history", of="a"), do("repair"), do("history", of="a")),
    case("backwards", "self_facts", W("a", "one"), W("a", "two"), do("link", which=["a", 2], to=["a", 1]), do("current"), do("history", of="a"), do("repair")),
    case("repair-of-two", "episodic", W("b", "x"), W("a", "y"), W("c", "z"), do("link", which=["b", 1], to=GONE), do("link", which=["a", 1], to=GONE), do("repair"), do("current")),
    case("forget-what-is-broken", "self_facts", *THREE, do("lose", which=["a", 2]), do("forget", which=[["a", 3]]), do("current")),
    # its test_episodic_lifecycle
    case("recalled-nothing", "episodic", W("a", "x"), do("reinforce", ids=[])),
    case("recalled-several", "episodic", W("a", "x"), W("b", "y"), W("c", "z"), do("reinforce", ids=["a", "b", "c"]), do("reinforce", ids=["b"])),
    case("recalled-and-changed", "episodic", W("a", "x"), do("reinforce", ids=["a"]), W("a", "y"), do("history", of="a")),
]


def S(relevance, hours, strength=1, again=None, importance=None):  # noqa: N802
    """How alike, how old, how often recalled, how long ago the last time, and what it weighs."""
    return {"relevance": relevance, "hours": hours, "strength": strength, "again": again, "importance": importance}


# Its test_recall_scoring and the numbers of test_episodic_lifecycle: what comes first, and why.
SCORES = [
    [S(0.5, 0), S(0.9, 0)],
    [S(0.7, 0, importance="0.0"), S(0.7, 0, importance="1.0")],
    [S(0.7, 5000), S(0.7, 0)],
    [S(0.1, 0), S(0.98, 9000)],
    [S(0.7, 480), S(0.7, 480, strength=4)],
    [S(0.7, 1440), S(0.7, 1440, strength=2, again=24)],
    [S(0.7, 1), S(0.7, 1), S(0.7, 1)],
    [S(0.7, 720), S(0.7, 720, strength=5), S(0.72, 0.5), S(0.3, 0, importance="0.9"), S(0.9, 24, importance="much"), S(0.9, 24, importance="7"), S(0.9, 24, importance="-1"), S(0.9, 24, importance=" 0.25 ")],
    [S(0.9, -5), S(0.9, 0), S(0.9, 10, again=-3)],
    [S(0.9, 0, importance="nan"), S(0.8, 0)],
    [],
]


# ---------------------------------------------------------------- below the stores


class Table:
    """What the stores ask of a database, and nothing that decides anything."""

    def __init__(self):
        self.rows = {}

    def of(self, persona_id, store_kind):
        return self.rows.setdefault((persona_id, store_kind), {})

    def move(self, at, id_, **new):
        at[id_] = at[id_].model_copy(update={"provenance": at[id_].provenance.model_copy(update=new)})

    def upsert(self, *, persona_id, store_kind, chunks, supersedes=None, requires=(), requires_kinds=()):
        at = self.of(persona_id, store_kind)
        for old, (version, _) in (supersedes or {}).items():
            p = at[old].provenance if old in at else None
            if p is None or p.version != version or p.superseded_by is not None:
                raise ChainConflictError("the version has moved", context={})
        for old, (_, new) in (supersedes or {}).items():
            self.move(at, old, superseded_by=new)
        at.update({c.id: c for c in chunks})

    def insert_once(self, *, persona_id, store_kind, chunks):
        at = self.of(persona_id, store_kind)
        if chunks[0].id in at:
            return False
        at.update({c.id: c for c in chunks})
        return True

    def get_all(self, *, persona_id, store_kind, include_embeddings=True):
        return list(self.of(persona_id, store_kind).values())

    def get_by_ids(self, *, persona_id, store_kind, ids):
        at = self.of(persona_id, store_kind)
        return [at[i] for i in ids if i in at]

    def get_by_logical_ids(self, *, persona_id, store_kind, logical_ids):
        return [c for c in self.of(persona_id, store_kind).values() if c.provenance.logical_id in logical_ids]

    def reinforce(self, *, persona_id, store_kind, ids, recalled_at):
        at = self.of(persona_id, store_kind)
        for i in ids:
            if i in at:
                at[i] = at[i].model_copy(update={"strength": at[i].strength + 1, "last_recalled_at": recalled_at})

    def relink(self, *, persona_id, store_kind, links, versions=None):
        for i, to in links.items():
            self.move(self.of(persona_id, store_kind), i, superseded_by=to)

    def delete_documents(self, *, persona_id, store_kind, ids):
        for i in ids:
            self.of(persona_id, store_kind).pop(i, None)


# ---------------------------------------------------------------- the outcomes


def outcome(case):
    table, audit, kind = Table(), MemoryAuditLogger(), case["store"]
    store = {"self_facts": SelfFactsStore, "worldview": WorldviewStore, "episodic": EpisodicStore}[kind](backend=table, audit_logger=audit)
    who, did = f"case-{case['name']}", []
    rows = lambda: table.of(who, kind)  # noqa: E731
    own = lambda i: f"{case['name']}/{i}"  # noqa: E731
    at = lambda of, version: next(c.id for c in rows().values() if (c.provenance.logical_id, c.provenance.version) == (own(of), version))  # noqa: E731

    def one(s):
        now = NOW + timedelta(minutes=len(did))
        src = SOURCE[s.get("source", "user")]
        more = {"source": src, "force": s.get("force", False), "reason": s.get("reason"), "written_by": s.get("by")}

        def chunk(c):
            p = ChunkProvenance(source=src, logical_id=own(c["of"]), written_at=now) if c.get("of") else None
            return PersonaChunk(id=own(c["id"]), text=c["text"], metadata=c.get("meta", {}), created_at=now, provenance=p)

        what = s["do"]
        if what in ("write", "batch"):
            # A caller that updates one it has written names the chain, as its own tests do.
            store.write(who, [chunk(c) for c in s.get("all", [s])], **more)
        elif what == "rollback":
            store.rollback(who, own(s["of"]), s["to"], **more)
        elif what == "forget":
            store.remove_documents(who, [at(*w) for w in s["which"]] + [own(i) for i in s.get("ids", [])])
        elif what == "history":
            return [c.provenance.version for c in store.history(who, own(s["of"]))]
        elif what == "current":
            return sorted([c.provenance.logical_id, c.provenance.version] for c in store.get_all(who))
        elif what == "once":
            p = ChunkProvenance(source=src, logical_id=own(s["id"]), written_at=now, written_by=s.get("by"))
            return store.write_once(who, [PersonaChunk(id=own(s["id"]), text=s["text"], created_at=now, provenance=p)])
        elif what == "reinforce":
            store.reinforce(who, [own(i) for i in s["ids"]])
        elif what == "repair":
            return store.repair(who, written_by="repair")
        elif what == "link":
            table.move(rows(), at(*s["which"]), superseded_by=at(*s["to"]) if isinstance(s["to"], list) else s["to"])
        elif what == "lose":
            del rows()[at(*s["which"])]
        return "ok"

    for s in case["steps"]:
        try:
            did.append(one(s))
        except PersonaError as e:
            did.append(type(e).__name__)
    left = sorted(rows().values(), key=lambda c: (c.provenance.logical_id, c.provenance.version))
    number = {c.id: c.provenance.version for c in left}
    show = lambda c, p: [p.logical_id, p.version, number.get(p.superseded_by), c.text, c.metadata, str(p.source), p.written_by, p.reason, c.content_hash, c.strength]  # noqa: E731
    log = [[str(e.action), str(e.source), e.written_by, e.reason, len(e.chunk_ids), e.logical_ids, e.metadata] for e in audit.events]
    return {"name": case["name"], "did": did, "left": [show(c, c.provenance) for c in left], "log": log}


def score(all_):
    ago = lambda h: NOW - timedelta(hours=h)  # noqa: E731
    settings = EpisodicSettings()
    chunks = [
        PersonaChunk(id=str(i), text="x", metadata={} if s["importance"] is None else {"importance": s["importance"]}, created_at=ago(s["hours"]), strength=s["strength"], last_recalled_at=None if s["again"] is None else ago(s["again"]))
        for i, s in enumerate(all_)
    ]
    found = [RecallCandidate(source=RecallSource.EPISODIC_RAW, key=c.id, chunk=c, relevance=s["relevance"], rank=i + 1) for i, (c, s) in enumerate(zip(chunks, all_, strict=True))]
    best = apply_composite_score(found, now=NOW, settings=RecallSettings(), episodic_settings=settings)
    return {"kept": [retention(c, now=NOW, settings=settings) for c in chunks], "order": [int(c.key) for c in best], "score": [c.composite_score for c in best]}


if __name__ == "__main__":
    is_ = {"cases": CASES, "out": [outcome(c) for c in CASES], "scores": [{"of": s, **score(s)} for s in SCORES]}
    file = HERE / "rules.json"
    if sys.argv[2:] == ["write"]:
        file.write_text(json.dumps(is_, ensure_ascii=False, separators=(",", ":")) + "\n", encoding="utf-8")
    was = json.loads(file.read_text(encoding="utf-8"))
    is_ = json.loads(json.dumps(is_))
    old = {o["name"]: o for o in was["out"]}
    other = [o["name"] for o in is_["out"] if o != old.get(o["name"])]
    print(len(is_["out"]) - len(other), "of", len(is_["out"]), "outcomes stand in rules.json; other:", other, "scores the same:", is_["scores"] == was.get("scores"))
    sys.exit(bool(other) or is_ != was)
