"""A small SQLite transport and audit log under persona-core's typed stores."""

import json
import re
import sqlite3
from datetime import UTC, datetime
from pathlib import Path

from persona.audit import AuditEvent
from persona.schema.chunks import ChunkProvenance, PersonaChunk, WriteSource

try:
    from persona.errors import ChainConflictError
except ImportError:  # 1.2.1 has no guard against two writers yet
    from persona.errors import PersonaError as ChainConflictError

TABLE = (Path(__file__).parent.parent / "table.sql").read_text(encoding="utf-8")
COLUMNS = "id,text,content_hash,metadata,logical_id,version,superseded_by,prov_source,written_at,written_by,reason,created_at,strength,last_recalled_at,fidelity_band,pinned,member_ids"
LITTLE = set((Path(__file__).parent.parent / "little.txt").read_text(encoding="utf-8").split())


def at(t):
    return None if t is None else t.astimezone(UTC).strftime("%Y-%m-%dT%H:%M:%S.%fZ")


def when(s):
    return None if s is None else datetime.fromisoformat(s)


def words_of(text: str, how: str) -> list[str]:
    """What is looked for. `words`: every word as it stands. `stems`: without the little words, and
    without the last letters of long ones. `grams`: every three letters of what is left."""
    words = list(dict.fromkeys(re.findall(r"[^\W_]+", text.lower())))
    if how != "words":
        words = [w for w in words if w not in LITTLE]
    if how == "stems":
        words = [w[: len(w) - (2 if len(w) > 5 else 1)] if len(w) > 4 else w for w in words]
    if how == "grams":
        words = [w[i : i + 3] for w in words for i in range(len(w) - 2)]
    return list(dict.fromkeys(w for w in words if len(w) >= 3))


def marks(values) -> str:
    return ",".join("?" * len(values))


class SqliteBackend:
    def __init__(self, file: str, how: str = "stems") -> None:
        self.db = sqlite3.connect(file, isolation_level=None)
        self.how = how
        self.db.execute("PRAGMA journal_mode=WAL")
        self.db.execute("PRAGMA secure_delete=ON")
        if not self.db.execute("SELECT 1 FROM sqlite_master WHERE name='memory_chunks'").fetchone():
            self.db.executescript(TABLE)
            self.db.execute("INSERT INTO memory_words(memory_words, rank) VALUES ('secure-delete', 1)")

    def all_or_nothing(self, what):
        self.db.execute("BEGIN IMMEDIATE")
        try:
            out = what()
        except BaseException as e:
            self.db.execute("ROLLBACK")
            if isinstance(e, sqlite3.IntegrityError) and "logical_id" in str(e):
                raise ChainConflictError("another writer was first", context={}) from None
            raise
        self.db.execute("COMMIT")
        return out

    def insert(self, persona_id, kind, c: PersonaChunk) -> None:
        p = c.provenance
        origin = (p.logical_id, p.version, p.superseded_by, str(p.source), at(p.written_at), p.written_by, p.reason) if p else (None,) * 7
        row = (
            persona_id, kind, c.id, c.text, c.content_hash, json.dumps(c.metadata, ensure_ascii=False), *origin,
            at(c.created_at), c.strength, at(c.last_recalled_at), c.band, int(c.pinned), json.dumps(c.member_ids) if c.member_ids else None,
        )
        self.db.execute(f"INSERT INTO memory_chunks (persona_id,kind,{COLUMNS}) VALUES ({marks(row)})", row)

    def _chunk(self, r, distance=None) -> PersonaChunk:
        p = ChunkProvenance(source=WriteSource(r[7]), logical_id=r[4], version=r[5], superseded_by=r[6], written_at=when(r[8]), written_by=r[9], reason=r[10]) if r[7] else None
        return PersonaChunk(
            id=r[0], text=r[1], content_hash=r[2], metadata=json.loads(r[3]), provenance=p, created_at=when(r[11]), strength=r[12],
            last_recalled_at=when(r[13]), band=r[14], pinned=bool(r[15]), member_ids=tuple(json.loads(r[16])) if r[16] else (), distance=distance,
        )

    def _rows(self, persona_id, kind, more="", args=()):
        q = f"SELECT {COLUMNS} FROM memory_chunks WHERE persona_id=? AND kind=? {more}"
        return [self._chunk(r) for r in self.db.execute(q, (persona_id, kind, *args))]

    def upsert(self, *, persona_id, store_kind, chunks, supersedes=None, requires=(), requires_kinds=()):
        if requires:
            raise NotImplementedError("no summaries in this trial")

        def write():
            for old, (version, new) in (supersedes or {}).items():
                q = "UPDATE memory_chunks SET superseded_by=? WHERE persona_id=? AND kind=? AND id=? AND version=? AND superseded_by IS NULL"
                if self.db.execute(q, (new, persona_id, store_kind, old, version)).rowcount != 1:
                    raise ChainConflictError("the version has moved", context={})
            # 1.2.1 hands the old version over as a whole row, with its link moved.
            for c in sorted(chunks, key=lambda c: not (c.provenance and c.provenance.superseded_by)):
                link = c.provenance.superseded_by if c.provenance else None
                q = "UPDATE memory_chunks SET superseded_by=? WHERE persona_id=? AND kind=? AND id=?"
                if self.db.execute(q, (link, persona_id, store_kind, c.id)).rowcount == 0:
                    self.insert(persona_id, store_kind, c)

        if chunks:
            self.all_or_nothing(write)

    def insert_once(self, *, persona_id, store_kind, chunks) -> bool:
        def write():
            if self.get_by_ids(persona_id=persona_id, store_kind=store_kind, ids=[chunks[0].id]):
                return False
            for c in chunks:
                self.insert(persona_id, store_kind, c)
            return True

        return self.all_or_nothing(write)

    def query(self, *, persona_id, store_kind, text, top_k, where=None):
        words = words_of(text, self.how)
        if not words:
            return []
        q = (
            f"SELECT {','.join('c.' + c for c in COLUMNS.split(','))}, f.r FROM (SELECT m.n n, bm25(memory_words) r "
            "FROM memory_words JOIN memory_chunks m ON m.n=memory_words.rowid WHERE memory_words MATCH ? AND m.persona_id=? "
            "AND m.kind=? AND m.superseded_by IS NULL ORDER BY r, m.n LIMIT ?) f JOIN memory_chunks c ON c.n=f.n ORDER BY f.r, f.n"
        )
        found = self.db.execute(q, (" OR ".join(f'"{w}"' for w in words), persona_id, store_kind, top_k)).fetchall()
        return [self._chunk(r, 1 - 0.9 * (r[-1] / found[0][-1])) for r in found]

    def get_all(self, *, persona_id, store_kind, include_embeddings=True):
        return self._rows(persona_id, store_kind)

    def count(self, *, persona_id, store_kind, include_superseded=False):
        more = "" if include_superseded else "AND superseded_by IS NULL"
        return self.db.execute(f"SELECT count(*) FROM memory_chunks WHERE persona_id=? AND kind=? {more}", (persona_id, store_kind)).fetchone()[0]

    def recent(self, *, persona_id, store_kind, limit):
        return self._rows(persona_id, store_kind, "AND superseded_by IS NULL ORDER BY created_at DESC, id DESC LIMIT ?", (limit,))

    def _among(self, persona_id, kind, column, values):
        return self._rows(persona_id, kind, f"AND {column} IN ({marks(values)})", values) if values else []

    def get_by_logical_ids(self, *, persona_id, store_kind, logical_ids):
        return self._among(persona_id, store_kind, "logical_id", logical_ids)

    def get_by_ids(self, *, persona_id, store_kind, ids):
        return self._among(persona_id, store_kind, "id", ids)

    def reinforce(self, *, persona_id, store_kind, ids, recalled_at):
        q = f"UPDATE memory_chunks SET strength=strength+1, last_recalled_at=? WHERE persona_id=? AND kind=? AND id IN ({marks(ids)})"
        self.db.execute(q, (at(recalled_at), persona_id, store_kind, *ids))

    def delete_documents(self, *, persona_id, store_kind, ids):
        self.db.execute(f"DELETE FROM memory_chunks WHERE persona_id=? AND kind=? AND id IN ({marks(ids)})", (persona_id, store_kind, *ids))

    def delete_persona(self, persona_id, store_kind):
        self.db.execute("DELETE FROM memory_chunks WHERE persona_id=? AND kind=?", (persona_id, store_kind))


class SqliteAudit:
    def __init__(self, backend: SqliteBackend) -> None:
        self.db = backend.db

    def emit(self, event: AuditEvent) -> None:
        self.db.execute("INSERT INTO audit (persona_id,event) VALUES (?,?)", (event.persona_id, event.model_dump_json()))

    def read(self, persona_id, **_):
        return [AuditEvent.model_validate_json(e) for (e,) in self.db.execute("SELECT event FROM audit WHERE persona_id=? ORDER BY n", (persona_id,))]
