"""Prepend to the generated Python suite for the bundled choose fixture."""
from collections import Counter
from inspect import signature
import json
from pathlib import Path


def validate(a, b, c):
    if a is None or c is None:
        raise ValueError("a and c must be booleans")
    return b if a and b is not None else c


observed = []
params = signature(validate)


def choose(*args, **kwargs):
    # Keep omitted names absent, then let Python enforce required arguments.
    observed.append(params.bind_partial(*args, **kwargs).arguments)
    return validate(*args, **kwargs)


def tearDownModule():
    report = json.loads(Path(__file__).with_name("cases.json").read_text(encoding="utf-8"))
    # unittest sorts methods by name. Compare counts, including duplicates.
    expected = Counter(json.dumps(row["inputs"], sort_keys=True) for row in report["cases"])
    actual = Counter(json.dumps(call, sort_keys=True) for call in observed)
    if not expected or actual != expected:
        raise AssertionError(f"Missing calls {expected - actual}, extra calls {actual - expected}")
