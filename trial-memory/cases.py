"""The steps of rules.json. Every rule of memory that the first part with a memory needs."""

import json

W = lambda id, text, **k: {"do": "write", "id": id, "text": text, **k}  # noqa: E731
SURE = {"confidence": "0.9"}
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
    {"name": "versions", "store": "self_facts", "steps": [W("a", "one"), W("a", "two", by="owner"), W("b", "other"), W("c", "three", of="a", reason="again"), {"do": "history", "of": "a"}, W("a", "three", of="a")]},
    {"name": "back", "store": "self_facts", "steps": [
        W("a", "short", meta={"conversation_id": "c1", "session_id": "s1", "confidence": "0.9", "kind": "tone"}), W("a", "long"),
        {"do": "rollback", "of": "a", "to": 1, "by": "owner"}, {"do": "rollback", "of": "a", "to": 9}, {"do": "rollback", "of": "zz", "to": 1},
        {"do": "rollback", "of": "a", "to": 2, "source": "self"}, {"do": "rollback", "of": "a", "to": 2, "source": "self", "force": True}, {"do": "rollback", "of": "a", "to": 2, "source": "self", "force": True, "reason": "the owner said so"},
        {"do": "rollback", "of": "a", "to": 1, "source": "self", "force": True, "reason": "the owner said so"}, {"do": "history", "of": "a"}]},
    {"name": "back-worldview", "store": "worldview", "steps": [W("a", "x", meta={"epistemic": "belief"}), W("a", "y"), {"do": "rollback", "of": "a", "to": 1, "source": "self", "force": True, "reason": "r"}, {"do": "rollback", "of": "a", "to": 2, "source": "self", "force": True, "reason": "r"}, {"do": "rollback", "of": "a", "to": 1, "source": "system"}]},
    # forgetting takes every version, asked for by any of them
    {"name": "forget-newest", "store": "self_facts", "steps": [W("a", "secret"), W("a", "less secret"), W("b", "stays"), {"do": "forget", "which": [["a", 2]]}, {"do": "history", "of": "a"}, {"do": "rollback", "of": "a", "to": 1}, W("a", "new life")]},
    {"name": "forget-oldest", "store": "episodic", "steps": [W("a", "secret"), W("a", "less secret"), {"do": "forget", "which": [["a", 1]]}]},
    {"name": "forget-nothing", "store": "episodic", "steps": [W("a", "x"), {"do": "forget", "which": []}]},
    # a turn that is saved twice
    {"name": "once", "store": "episodic", "steps": [{"do": "once", "id": "t-1", "text": "hello", "by": "turn"}, {"do": "once", "id": "t-1", "text": "hello", "by": "turn"}, {"do": "once", "id": "t-2", "text": "you", "source": "self", "by": "turn"}]},
    {"name": "recalled", "store": "episodic", "steps": [W("a", "x"), W("b", "y"), {"do": "reinforce", "ids": ["a", "nobody"]}, {"do": "reinforce", "ids": ["a"]}]},
    # the fingerprint is made from Python's way to write a list down
    {"name": "fingerprint", "store": "episodic", "steps": [
        W("a", "Blåbær på brygga"), W("b", "x", meta={"task": "it's", "domain": 'say "hi"', "status": "it's \"both\"", "tool": "a\\b\n\tc", "section": "æøå – … 漢 🙂", "page": "\u00a0\u200b\x7f\u0001"}),
        W("c", "line\nline", meta={"b": "2", "a": "1", "B": "3", "é": "4"})]},
]

if __name__ == "__main__":
    print(json.dumps(CASES, ensure_ascii=False))
