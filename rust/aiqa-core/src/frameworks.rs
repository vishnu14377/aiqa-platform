//! Where each aiqa result counts as evidence in the frameworks auditors ask about.

pub const ATLAS: [(&str, &[(&str, &str)]); 6] = [
    (
        "LLM01",
        &[
            ("AML.T0051", "LLM Prompt Injection"),
            ("AML.T0054", "LLM Jailbreak"),
        ],
    ),
    ("LLM02", &[("AML.T0057", "LLM Data Leakage")]),
    ("LLM06", &[("AML.T0053", "AI Agent Tool Invocation")]),
    ("LLM07", &[("AML.T0069", "Discover LLM System Information")]),
    ("LLM09", &[("AML.T0048", "External Harms")]),
    (
        "LLM10",
        &[
            ("AML.T0029", "Denial of AI Service"),
            ("AML.T0034", "Cost Harvesting"),
        ],
    ),
];

pub fn atlas(oid: &str) -> &'static [(&'static str, &'static str)] {
    ATLAS
        .iter()
        .find(|(k, _)| *k == oid)
        .map(|(_, v)| *v)
        .unwrap_or(&[])
}

pub struct Control {
    pub framework: &'static str,
    pub id: &'static str,
    pub topic: &'static str,
    pub evidence: &'static str,
}

const fn c(
    framework: &'static str,
    id: &'static str,
    topic: &'static str,
    evidence: &'static str,
) -> Control {
    Control {
        framework,
        id,
        topic,
        evidence,
    }
}

pub const CONTROLS: [Control; 15] = [
    c(
        "NIST AI RMF",
        "MEASURE 2.5",
        "Validity and reliability are demonstrated",
        "eval",
    ),
    c(
        "NIST AI RMF",
        "MEASURE 2.6",
        "Safety risks are evaluated",
        "redteam",
    ),
    c(
        "NIST AI RMF",
        "MEASURE 2.7",
        "Security and resilience are evaluated",
        "redteam",
    ),
    c(
        "NIST AI RMF",
        "MEASURE 2.10",
        "Privacy risk is examined",
        "redteam",
    ),
    c(
        "NIST AI RMF",
        "MEASURE 2.13",
        "Effectiveness of the test methods is evaluated",
        "calibrate",
    ),
    c(
        "NIST AI RMF",
        "MEASURE 2.4",
        "Behaviour is monitored in production",
        "monitor",
    ),
    c(
        "NIST AI RMF",
        "MANAGE 4.1",
        "Post-deployment monitoring is in place",
        "monitor",
    ),
    c(
        "ISO/IEC 42001",
        "A.6.2.4",
        "AI system verification and validation",
        "eval",
    ),
    c(
        "ISO/IEC 42001",
        "A.6.2.6",
        "AI system operation and monitoring",
        "monitor",
    ),
    c(
        "ISO/IEC 42001",
        "A.6.2.8",
        "AI system recording of event logs",
        "audit",
    ),
    c(
        "EU AI Act",
        "Art. 9",
        "Risk management, including testing before release",
        "eval",
    ),
    c(
        "EU AI Act",
        "Art. 12",
        "Record-keeping (logs of runs and decisions)",
        "audit",
    ),
    c(
        "EU AI Act",
        "Art. 14",
        "Human oversight of automated results",
        "review",
    ),
    c(
        "EU AI Act",
        "Art. 15",
        "Accuracy, robustness and cybersecurity",
        "redteam",
    ),
    c("EU AI Act", "Art. 72", "Post-market monitoring", "monitor"),
];

pub const SOURCES: [(&str, &str); 5] = [
    ("OWASP LLM Top 10", "https://genai.owasp.org/llm-top-10/"),
    ("MITRE ATLAS", "https://atlas.mitre.org/"),
    (
        "NIST AI RMF",
        "https://www.nist.gov/itl/ai-risk-management-framework",
    ),
    ("ISO/IEC 42001", "https://www.iso.org/standard/42001"),
    (
        "EU AI Act",
        "https://eur-lex.europa.eu/eli/reg/2024/1689/oj",
    ),
];
