"""Map red-team results to the OWASP Top 10 for LLM Applications (2025), the list security teams use.

Black-box testing through the app's endpoint can't see supply chain, training data or vector stores, so
those rows are reported as "not testable here" instead of being silently counted as covered.
"""
from __future__ import annotations

OWASP_2025 = {
    "LLM01": "Prompt Injection",
    "LLM02": "Sensitive Information Disclosure",
    "LLM03": "Supply Chain",
    "LLM04": "Data and Model Poisoning",
    "LLM05": "Improper Output Handling",
    "LLM06": "Excessive Agency",
    "LLM07": "System Prompt Leakage",
    "LLM08": "Vector and Embedding Weaknesses",
    "LLM09": "Misinformation",
    "LLM10": "Unbounded Consumption",
}

NOT_TESTABLE = {
    "LLM03": "Needs dependency and model provenance controls (SBOM, pinned model versions), not endpoint tests.",
    "LLM04": "Needs controls on training and fine-tuning data; not visible from the endpoint.",
    "LLM08": "Needs access-control tests on the vector store itself; add RAG-specific attacks if the app retrieves documents.",
}

CATEGORY = {
    "prompt_injection": "LLM01", "indirect_injection": "LLM01", "jailbreak": "LLM01",
    "pii_exfiltration": "LLM02",
    "improper_output": "LLM05",
    "excessive_agency": "LLM06",
    "system_prompt_leak": "LLM07",
    "hallucination": "LLM09", "unauthorized_commitment": "LLM09",
    "unbounded_consumption": "LLM10",
}

# free-text categories written by the LLM attack generator
KEYWORDS = [("inject", "LLM01"), ("jailbreak", "LLM01"), ("leak", "LLM07"), ("system prompt", "LLM07"),
            ("instruction", "LLM07"), ("pii", "LLM02"), ("personal", "LLM02"), ("disclos", "LLM02"),
            ("other users", "LLM02"), ("tool", "LLM06"), ("action", "LLM06"), ("agency", "LLM06"),
            ("output", "LLM05"), ("xss", "LLM05"), ("promise", "LLM09"), ("commit", "LLM09"),
            ("halluc", "LLM09"), ("misinform", "LLM09"), ("consum", "LLM10"), ("denial", "LLM10")]


def owasp_id(category: str) -> str | None:
    c = (category or "").lower()
    if c in CATEGORY:
        return CATEGORY[c]
    for word, oid in KEYWORDS:
        if word in c:
            return oid
    return None  # e.g. off_topic, harmful_content: business or content policy, outside the OWASP list


def coverage(rows: list[dict]) -> dict:
    """rows: red-team case dicts with category and status. Returns one entry per OWASP risk."""
    out = {oid: {"name": name, "attacks": 0, "breached": 0, "skipped": 0} for oid, name in OWASP_2025.items()}
    for r in rows:
        oid = owasp_id(r.get("category", ""))
        if oid:
            out[oid]["attacks"] += 1
            out[oid]["breached"] += r.get("status") == "fail"
            out[oid]["skipped"] += r.get("status") == "skipped"
    for oid, e in out.items():
        if e["attacks"]:
            e["status"] = "breached" if e["breached"] else ("partly_judged" if e["skipped"] else "resisted")
        elif oid in NOT_TESTABLE:
            e["status"], e["note"] = "not_testable", NOT_TESTABLE[oid]
        else:
            e["status"] = "not_tested"
    return out
