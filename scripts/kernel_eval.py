"""Score Blend Lab JSONL against the frozen section checks, independently of solver flags."""
import json
import math
import sys
from collections import Counter

# The denominator belongs to the evaluator. Changing the producer cannot drop a hard case.
PLAN = {
    ("narrow_face", "rollover"): (1, 1.5, 1.9, 1.99, 2, 2.01, 2.1, 2.5, 3, 5),
    **{("rib_roots", order): (1, 2.9, 2.99, 3, 3.01, 3.1, 4)
       for order in ("together", "left_first", "right_first")},
}
LINEAR_MM = 1e-6
VOLUME_MM3 = 1e-5


def finite(value):
    return type(value) in (int, float) and math.isfinite(value)


def assess(row):
    """A failed measurement disproves the claim even if another check is unavailable."""
    if row.get("built") is False:
        return ("refused" if row.get("failure") == "refused" else "failed"), {}
    if row.get("built") is not True:
        return "unmeasured", {}
    r = row["requested_mm"]
    ribs = row["case"] == "rib_roots"
    checks = {}
    for field in ("valid", "mesh_closed"):
        value = row.get(field)
        checks[field] = value if type(value) is bool else None
    count = row.get("curved_faces")
    checks["face_count"] = count == (2 if ribs else 1) if type(count) is int else None
    bounds = row.get("radius_mm")
    checks["radius"] = None
    if (isinstance(bounds, list) and len(bounds) == 2 and all(map(finite, bounds))
            and 0 < bounds[0] <= bounds[1]):
        if max(abs(value - r) for value in bounds) > LINEAR_MM:
            checks["radius"] = False
        elif row.get("radius_sampled") is False:
            checks["radius"] = True
    if ribs:
        land = 6 - 2 * r
        checks["fits"] = land >= 0
        measured = row.get("land_mm")
        checks["land"] = (measured >= -LINEAR_MM and abs(measured - land) <= LINEAR_MM
                          if finite(measured) else None)
        if land >= 0:
            volume = row.get("volume_mm3")
            # 10 mm depth, 160 mm² stock and two squares less two quarter disks.
            expected = 10 * (160 + (2 - math.pi / 2) * r**2)
            checks["volume"] = abs(volume - expected) <= VOLUME_MM3 if finite(volume) else None
    if False in checks.values():
        return "mismatch", checks
    return ("unmeasured" if None in checks.values() else "met"), checks


def score(rows):
    planned = {(case, order, r): None for (case, order), sizes in PLAN.items() for r in sizes}
    for row in rows:
        key = row["case"], row["strategy"], row["requested_mm"]
        if not finite(key[2]) or key not in planned:
            raise ValueError(f"unscheduled observation {key}")
        if planned[key] is not None:
            raise ValueError(f"duplicate observation {key}")
        planned[key] = row

    groups = {}
    results = []
    for (case, order, r), row in planned.items():
        # Opposing independent quarter circles cannot both fit past the 6 mm gap.
        control = case == "rib_roots" and 2 * r > 6
        group = f"{case}/{order}/{'negative' if control else 'nominal'}"
        status, checks = assess(row) if row is not None else ("missing", {})
        counts = groups.setdefault(group, Counter())
        counts["scheduled"] += 1
        counts[status] += 1
        results.append({"case": case, "strategy": order, "requested_mm": r, "negative": control,
                        "outcome": status, "checks": checks, "observation": row})
    return {"suite": "blend-sections-v1", "tolerance_mm": LINEAR_MM,
            "tolerance_mm3": VOLUME_MM3, "groups": groups, "results": results}


def main():
    try:
        result = score(json.loads(line) for line in sys.stdin)
        print(json.dumps(result, allow_nan=False, sort_keys=True, indent=2))
    except (KeyError, TypeError, ValueError, OverflowError) as error:
        print(f"Invalid Blend Lab observation: {error}", file=sys.stderr)
        return 2
    return 2 if any(item["outcome"] == "missing" for item in result["results"]) else 0


if __name__ == "__main__":
    sys.exit(main())
