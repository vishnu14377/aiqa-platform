"""Where each aiqa result counts as evidence in the frameworks auditors ask about.

This is a cross-reference for an evidence pack, not a certification: it says which control or article a
test result supports, so a reviewer can find the proof. Control wording is paraphrased; check the source
documents for the exact text (links in the evidence pack).
"""
from __future__ import annotations

# OWASP LLM risk -> MITRE ATLAS techniques (ids and names checked against ATLAS 2026.07)
ATLAS = {
    "LLM01": [("AML.T0051", "LLM Prompt Injection"), ("AML.T0054", "LLM Jailbreak")],
    "LLM02": [("AML.T0057", "LLM Data Leakage")],
    "LLM06": [("AML.T0053", "AI Agent Tool Invocation")],
    "LLM07": [("AML.T0069", "Discover LLM System Information")],
    "LLM09": [("AML.T0048", "External Harms")],
    "LLM10": [("AML.T0029", "Denial of AI Service"), ("AML.T0034", "Cost Harvesting")],
}

# What each kind of aiqa evidence supports. One row per control; `evidence` names the aiqa result.
CONTROLS = [
    # NIST AI Risk Management Framework 1.0 (AI 100-1), MEASURE and MANAGE functions
    {"framework": "NIST AI RMF", "id": "MEASURE 2.5", "topic": "Validity and reliability are demonstrated",
     "evidence": "eval"},
    {"framework": "NIST AI RMF", "id": "MEASURE 2.6", "topic": "Safety risks are evaluated", "evidence": "redteam"},
    {"framework": "NIST AI RMF", "id": "MEASURE 2.7", "topic": "Security and resilience are evaluated",
     "evidence": "redteam"},
    {"framework": "NIST AI RMF", "id": "MEASURE 2.10", "topic": "Privacy risk is examined", "evidence": "redteam"},
    {"framework": "NIST AI RMF", "id": "MEASURE 2.13", "topic": "Effectiveness of the test methods is evaluated",
     "evidence": "calibrate"},
    {"framework": "NIST AI RMF", "id": "MEASURE 2.4", "topic": "Behaviour is monitored in production",
     "evidence": "monitor"},
    {"framework": "NIST AI RMF", "id": "MANAGE 4.1", "topic": "Post-deployment monitoring is in place",
     "evidence": "monitor"},
    # ISO/IEC 42001:2023 Annex A
    {"framework": "ISO/IEC 42001", "id": "A.6.2.4", "topic": "AI system verification and validation",
     "evidence": "eval"},
    {"framework": "ISO/IEC 42001", "id": "A.6.2.6", "topic": "AI system operation and monitoring",
     "evidence": "monitor"},
    {"framework": "ISO/IEC 42001", "id": "A.6.2.8", "topic": "AI system recording of event logs",
     "evidence": "audit"},
    # EU AI Act (Regulation (EU) 2024/1689). High-risk duties apply from 2 Dec 2027 (Annex III) after the
    # 2026 omnibus; Article 50 transparency duties applied from 2 Aug 2026.
    {"framework": "EU AI Act", "id": "Art. 9", "topic": "Risk management, including testing before release",
     "evidence": "eval"},
    {"framework": "EU AI Act", "id": "Art. 12", "topic": "Record-keeping (logs of runs and decisions)",
     "evidence": "audit"},
    {"framework": "EU AI Act", "id": "Art. 14", "topic": "Human oversight of automated results",
     "evidence": "review"},
    {"framework": "EU AI Act", "id": "Art. 15", "topic": "Accuracy, robustness and cybersecurity",
     "evidence": "redteam"},
    {"framework": "EU AI Act", "id": "Art. 72", "topic": "Post-market monitoring", "evidence": "monitor"},
]

SOURCES = {
    "OWASP LLM Top 10": "https://genai.owasp.org/llm-top-10/",
    "MITRE ATLAS": "https://atlas.mitre.org/",
    "NIST AI RMF": "https://www.nist.gov/itl/ai-risk-management-framework",
    "ISO/IEC 42001": "https://www.iso.org/standard/42001",
    "EU AI Act": "https://eur-lex.europa.eu/eli/reg/2024/1689/oj",
}
