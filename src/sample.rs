//! Built in sample specs used by the demo and the evaluation gates.

pub const DISCOUNT_SPEC: &str = r#"{
  "function": "apply_discount",
  "description": "Apply a percent discount to a price, with member and bulk adjustments.",
  "params": [
    {"name": "price", "type": "float", "min": 0, "max": 10000},
    {"name": "percent", "type": "int", "min": 0, "max": 100},
    {"name": "member", "type": "bool"},
    {"name": "code", "type": "string", "min_length": 0, "max_length": 16, "pattern": "alphanumeric", "nullable": true},
    {"name": "items", "type": "array", "element": "int", "min_length": 0, "max_length": 50}
  ],
  "returns": {"type": "float"},
  "branches": [
    {"name": "member discount", "when": "member == true"},
    {"name": "bulk order", "when": "items.length >= 10"},
    {"name": "promo code", "when": "code != null && code.length >= 4"},
    {"name": "full discount", "when": "percent >= 100"}
  ],
  "errors": [
    {"name": "negative price", "when": "price < 0", "error": "ValueError"},
    {"name": "percent over range", "when": "percent > 100", "error": "ValueError"}
  ],
  "invariants": ["result >= 0", "result <= price"]
}
"#;

pub const SIGNUP_SPEC: &str = r#"{
  "function": "validate_signup",
  "description": "Validate a signup form and return the account tier.",
  "params": [
    {"name": "email", "type": "string", "min_length": 3, "max_length": 64, "pattern": "email"},
    {"name": "age", "type": "int", "min": 13, "max": 120},
    {"name": "tier", "type": "enum", "values": ["free", "pro", "team"]},
    {"name": "referral", "type": "string", "max_length": 12, "pattern": "slug", "nullable": true}
  ],
  "returns": {"type": "string"},
  "branches": [
    {"name": "paid tier", "when": "tier == \"pro\" || tier == \"team\""},
    {"name": "minor account", "when": "age < 18"},
    {"name": "referred signup", "when": "referral != null"}
  ],
  "errors": [
    {"name": "underage", "when": "age < 13", "error": "ValueError"}
  ],
  "invariants": ["result is one of free, pro, team"]
}
"#;

pub const DEAD_BRANCH_SPEC: &str = r#"{
  "function": "clamp_score",
  "description": "Clamp a score into range.",
  "params": [
    {"name": "score", "type": "int", "min": 0, "max": 100}
  ],
  "returns": {"type": "int"},
  "branches": [
    {"name": "impossible window", "when": "score > 80 && score < 20"},
    {"name": "top band", "when": "score >= 90"}
  ],
  "invariants": ["result >= 0", "result <= 100"]
}
"#;
