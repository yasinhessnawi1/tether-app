CREATE TABLE memory_chunks (
  n INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE,
  persona_id TEXT NOT NULL, kind TEXT NOT NULL, text TEXT NOT NULL,
  content_hash TEXT NOT NULL, metadata TEXT NOT NULL, logical_id TEXT NOT NULL, version INTEGER NOT NULL,
  superseded_by TEXT, prov_source TEXT NOT NULL, written_at TEXT NOT NULL, written_by TEXT, reason TEXT,
  created_at TEXT NOT NULL, strength INTEGER NOT NULL DEFAULT 1, last_recalled_at TEXT,
  mark TEXT NOT NULL);
CREATE UNIQUE INDEX uq_memory_chain_head ON memory_chunks (persona_id, kind, logical_id) WHERE superseded_by IS NULL;
CREATE INDEX memory_chain ON memory_chunks (persona_id, kind, logical_id);
CREATE INDEX memory_new ON memory_chunks (persona_id, kind, created_at, id);
CREATE VIRTUAL TABLE memory_words USING fts5(text, content='memory_chunks', content_rowid='n', tokenize='trigram');
CREATE TRIGGER words_in AFTER INSERT ON memory_chunks BEGIN
  INSERT INTO memory_words(rowid, text) VALUES (new.n, new.text); END;
CREATE TRIGGER words_out AFTER DELETE ON memory_chunks BEGIN
  INSERT INTO memory_words(memory_words, rowid, text) VALUES ('delete', old.n, old.text); END;
CREATE TABLE audit (n INTEGER PRIMARY KEY, persona_id TEXT NOT NULL, event TEXT NOT NULL);
-- Rows that Tether has not written, until the person has seen them.
CREATE TABLE memory_foreign (n INTEGER PRIMARY KEY, persona_id TEXT NOT NULL, row TEXT NOT NULL);
INSERT INTO memory_words(memory_words, rank) VALUES ('secure-delete', 1);
