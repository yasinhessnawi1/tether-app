"""One line in, one line out. The stores are persona-core's own; only what lies below them is new."""

import json
import sys
from datetime import UTC, datetime, timedelta

from persona.errors import PersonaError
from persona.schema.chunks import ChunkProvenance, PersonaChunk, WriteSource
from persona.stores.episodic import EpisodicStore
from persona.stores.lifecycle import EpisodicSettings, retention
from persona.stores.self_facts import SelfFactsStore
from persona.stores.worldview import WorldviewStore

from backend import SqliteAudit, SqliteBackend, at

P = "trial"
SOURCE = {"system": WriteSource.SYSTEM, "user": WriteSource.USER, "self": WriteSource.PERSONA_SELF}


class Engine:
    def __init__(self, file: str) -> None:
        self.db = SqliteBackend(file)
        self.audit = SqliteAudit(self.db)
        self.stores = {k.STORE_KIND: k(backend=self.db, audit_logger=self.audit) for k in (SelfFactsStore, WorldviewStore, EpisodicStore)}

    def load(self, q):
        now = datetime.now(UTC)

        def put():
            for line in open(q["file"], encoding="utf-8"):
                e = json.loads(line)
                t = now - timedelta(days=e["days"])
                p = ChunkProvenance(source=WriteSource.USER, logical_id=e["id"], written_at=t, written_by="load")
                self.db.insert(P, "episodic", PersonaChunk(id=e["id"], text=e["text"], created_at=t, provenance=p))

        self.db.all_or_nothing(put)
        for i in range(30):
            c = PersonaChunk(id=f"{P}::self_facts::{i:04d}", text=f"Short answers, please, and the reason after them ({i}).", created_at=now)
            self.stores["self_facts"].write(P, [c], source=WriteSource.USER)
        return {"rows": self.db.count(persona_id=P, store_kind="episodic")}

    def once(self, who, chunks):
        episodic = self.stores["episodic"]
        # 1.2.1 has no write_once yet.
        return episodic.write_once(who, chunks) if hasattr(episodic, "write_once") else self.db.insert_once(persona_id=who, store_kind="episodic", chunks=chunks)

    def save(self, q):
        now, both = datetime.now(UTC), []
        for who, src in (("owner", WriteSource.USER), ("persona", WriteSource.PERSONA_SELF)):
            id_ = f"{P}::episodic::t-{q['turn']}-{who}"
            both.append(PersonaChunk(id=id_, text=q[who], created_at=now, provenance=ChunkProvenance(source=src, logical_id=id_, written_at=now, written_by="turn")))
        return {"new": self.once(P, both)}

    def recall(self, q):
        """`rank`: words (as found), old (EpisodicStore.query), sum (persona.recall's composite)."""
        self.db.how = q.get("how", "stems")
        k, rank = q.get("k", 8), q.get("rank", "old")
        episodic = self.stores["episodic"]
        if rank == "old":
            return {"ids": [c.id for c in episodic.query(P, q["text"], k)]}
        found = super(EpisodicStore, episodic).query(P, q["text"], 3 * k)
        if rank == "sum":
            # persona.recall.scoring's sum. The package itself does not load here: it asks for pgvector.
            now = datetime.now(UTC)
            found.sort(key=lambda c: -(1 - c.distance + 0.35 * retention(c, now=now, settings=EpisodicSettings()) + 0.35 * float(c.metadata.get("importance", 0))))
        return {"ids": [c.id for c in found[:k]]}

    def prepare(self, q):
        self.db.how = q.get("how", "stems")
        holds = self.stores["self_facts"].get_all(P)
        said = self.stores["episodic"].query(P, q["text"], 8)
        known = {s.id for s in said}
        said += [c for c in self.stores["episodic"].recent(P, 2) if c.id not in known]
        return {"holds": [c.text for c in holds], "said": [{"at": at(c.created_at), "text": c.text} for c in said]}

    def rules(self, q):
        return {"out": [self.case(c) for c in q["cases"]]}

    def case(self, case):
        store, kind = self.stores[case["store"]], case["store"]
        who, did = f"case-{case['name']}", []

        def one(s):
            now = datetime(2026, 1, 1, tzinfo=UTC) + timedelta(minutes=len(did))
            src = SOURCE[s.get("source", "user")]
            more = {"source": src, "force": s.get("force", False), "reason": s.get("reason"), "written_by": s.get("by")}
            if s["do"] == "write":
                p = ChunkProvenance(source=src, logical_id=s["of"], written_at=now) if s.get("of") else None
                store.write(who, [PersonaChunk(id=s["id"], text=s["text"], metadata=s.get("meta", {}), created_at=now, provenance=p)], **more)
            elif s["do"] == "rollback":
                store.rollback(who, s["of"], s["to"], **more)
            elif s["do"] == "forget":
                rows = self.db.get_all(persona_id=who, store_kind=kind)
                store.remove_documents(who, [c.id for c in rows if [c.provenance.logical_id, c.provenance.version] in s["which"]])
            elif s["do"] == "history":
                return [c.provenance.version for c in store.history(who, s["of"])]
            elif s["do"] == "once":
                p = ChunkProvenance(source=src, logical_id=s["id"], written_at=now, written_by=s.get("by"))
                return self.once(who, [PersonaChunk(id=s["id"], text=s["text"], created_at=now, provenance=p)])
            elif s["do"] == "reinforce":
                store.reinforce(who, s["ids"])
            return "ok"

        # An id is there once in the whole file, so each case has its own.
        own = lambda i: f"{case['name']}/{i}"  # noqa: E731
        for s in case["steps"]:
            s = {**s, **{k: own(s[k]) for k in ("id", "of") if s.get(k)}}
            s |= {"which": [[own(i), v] for i, v in s.get("which", [])], "ids": [own(i) for i in s.get("ids", [])]}
            try:
                did.append(one(s))
            except (PersonaError, TypeError) as e:
                did.append(type(e).__name__)
        rows = sorted(self.db.get_all(persona_id=who, store_kind=kind), key=lambda c: (c.provenance.logical_id, c.provenance.version))
        number = {c.id: c.provenance.version for c in rows}
        left = [
            [p.logical_id, p.version, number.get(p.superseded_by), c.text, c.metadata, str(p.source), p.written_by, p.reason, c.content_hash, c.strength]
            for c in rows
            for p in [c.provenance]
        ]
        log = [[str(e.action), str(e.source), e.written_by, e.reason, len(e.chunk_ids), e.logical_ids, e.metadata] for e in self.audit.read(who)]
        return {"name": case["name"], "did": did, "left": left, "log": log}

    def about(self, _):
        names = {m.split(".")[0] for m in sys.modules}
        found = sorted(m for m in names if "site-packages" in (getattr(sys.modules.get(m), "__file__", None) or ""))
        return {"sqlite": self.db.db.execute("SELECT sqlite_version()").fetchone()[0], "packages": found}


def main() -> None:
    engine = Engine(sys.argv[1])
    sys.stdin.reconfigure(encoding="utf-8")
    sys.stdout.reconfigure(encoding="utf-8")
    for line in sys.stdin:
        q = json.loads(line)
        print(json.dumps({"ok": True, **getattr(engine, q["op"])(q)}, ensure_ascii=False), flush=True)


main()
