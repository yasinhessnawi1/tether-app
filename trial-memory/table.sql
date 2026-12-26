CREATE TABLE IF NOT EXISTS memory_chunks (
  n INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE,
  persona_id TEXT NOT NULL, kind TEXT NOT NULL, text TEXT NOT NULL,
  content_hash TEXT NOT NULL, metadata TEXT NOT NULL, logical_id TEXT, version INTEGER,
  superseded_by TEXT, prov_source TEXT, written_at TEXT, written_by TEXT, reason TEXT,
  created_at TEXT NOT NULL, strength INTEGER NOT NULL DEFAULT 1, last_recalled_at TEXT,
  fidelity_band INTEGER NOT NULL DEFAULT 0, pinned INTEGER NOT NULL DEFAULT 0, member_ids TEXT);
CREATE UNIQUE INDEX IF NOT EXISTS uq_memory_chain_head ON memory_chunks (persona_id, kind, logical_id)
  WHERE superseded_by IS NULL;
CREATE INDEX IF NOT EXISTS memory_chain ON memory_chunks (persona_id, kind, logical_id);
CREATE INDEX IF NOT EXISTS memory_new ON memory_chunks (persona_id, kind, created_at, id);
CREATE VIRTUAL TABLE IF NOT EXISTS memory_words USING fts5(text, content='memory_chunks',
  content_rowid='n', tokenize='trigram');
CREATE TRIGGER IF NOT EXISTS words_in AFTER INSERT ON memory_chunks BEGIN
  INSERT INTO memory_words(rowid, text) VALUES (new.n, new.text); END;
CREATE TRIGGER IF NOT EXISTS words_out AFTER DELETE ON memory_chunks BEGIN
  INSERT INTO memory_words(memory_words, rowid, text) VALUES ('delete', old.n, old.text); END;
CREATE TABLE IF NOT EXISTS audit (n INTEGER PRIMARY KEY, persona_id TEXT NOT NULL, event TEXT NOT NULL);
