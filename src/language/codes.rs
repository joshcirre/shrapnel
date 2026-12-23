//! Stable machine-readable diagnostic codes and structured suggestions.
//! Keeps Shrapnel's plain-language error voice while letting coding agents
//! classify and act on diagnostics reliably.

/// Classify an error message into a stable `snake_case` diagnostic code and an
/// optional actionable suggestion extracted from the message.
pub fn classify(message: &str) -> (&'static str, Option<String>) {
    let code = if message.contains("Invariant ") && message.contains(" broken") {
        "invariant_violation"
    } else if message.contains("Unknown type ") {
        "unknown_type"
    } else if message.contains("Unknown table ") {
        "unknown_table"
    } else if message.contains("Unknown action ") || message.contains("is not available to ") {
        "unknown_action"
    } else if message.contains("Unknown signal ")
        || message.contains("Unknown effect ")
        || message.contains("Unknown provider ")
    {
        "unknown_signal"
    } else if message.contains("Must declare ") {
        "missing_capability"
    } else if message.contains("Duplicate ") {
        "duplicate_declaration"
    } else if message.contains("Unexpected indentation")
        || message.contains("Indent blocks with spaces")
        || message.contains("Expected an indented block")
    {
        "indentation_error"
    } else if message.contains("Unclosed `") || message.contains("Unmatched `") {
        "unclosed_delimiter"
    } else if message.contains("Unknown operator ") {
        "unknown_operator"
    } else if message.contains("Unknown value ") || message.contains("Unknown field ") {
        "unknown_name"
    } else if message.contains("needs an expectation") {
        "missing_expectation"
    } else if message.contains("Expected the decision to be blocked")
        || message.contains("The page doesn't offer ")
        || message.contains("The page doesn't say ")
        || message.contains("Expected ")
    {
        "expectation_failed"
    } else if message.contains("can be none")
        || message.contains("is always there, so it is never none")
        || message.contains("is always none")
    {
        "optional_mismatch"
    } else if message.contains("has no `") || message.contains("has no column `") {
        "unknown_member"
    } else if message.contains("Expected an app declaration")
        || message.contains("Expected a workspace declaration")
        || message.contains("Start with `app Name`")
    {
        "syntax_error"
    } else if message.contains("Fuse failed with ")
        || message.contains("No active fuse")
        || message.contains("After crash and replay")
    {
        "fuse_drill_error"
    } else if message.contains("Instruction budget exhausted")
        || message.contains("Too much text, or too many items")
    {
        "resource_limit"
    } else {
        "diagnostic_error"
    };

    let suggestion = extract_suggestion(message);
    (code, suggestion)
}

fn extract_suggestion(message: &str) -> Option<String> {
    const MARKERS: &[&str] = &[
        "Write `",
        "Use `",
        "Say ",
        "Place ",
        "Leave out ",
        "Put ",
        "Did you mean ",
        "Check first, ",
        "Declare it ",
        "Choose another ",
        "Add `",
    ];
    for marker in MARKERS {
        if let Some(at) = message.find(marker) {
            let tail = message[at..].trim();
            if !tail.is_empty() && tail.len() < message.len() {
                return Some(tail.to_owned());
            }
        }
    }
    None
}
