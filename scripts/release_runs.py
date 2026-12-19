"""Collect release workflow evidence from repository-relative GitHub API responses."""

from datetime import datetime
import re
from urllib.parse import urlencode


EVENTS = {
    "ci": {"push"},
    "kani": {"push"},
    "coverage": {"push"},
    "codec": {"push"},
    "codec-nightly": {"schedule", "workflow_dispatch"},
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def fetch(get, relative):
    try:
        value = get(relative)
    except Exception as error:
        raise ValueError(f"could not fetch {relative}") from error
    require(isinstance(value, dict), f"invalid response for {relative}")
    return value


def pages(get, endpoint, key, **filters):
    rows = []
    ids = set()
    total = None
    page = 1
    while True:
        query = urlencode(dict(filters, per_page=100, page=page))
        response = fetch(get, f"{endpoint}?{query}")
        count = response.get("total_count")
        batch = response.get(key)
        require(type(count) is int and count >= 0 and isinstance(batch, list),
                f"invalid {key} page")
        if total is None:
            total = count
        require(count == total and len(rows) + len(batch) <= total,
                f"inconsistent {key} count")
        for row in batch:
            require(isinstance(row, dict), f"invalid {key} entry")
            identifier = row.get("id")
            require(type(identifier) is int and identifier > 0 and identifier not in ids,
                    f"invalid or duplicate {key} ID")
            ids.add(identifier)
        rows.extend(batch)
        if len(rows) == total:
            return rows
        require(batch, f"incomplete {key} pagination")
        page += 1


def timestamp(value):
    require(isinstance(value, str) and re.fullmatch(
        r"[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z", value
    ), "invalid GitHub timestamp")
    return datetime.fromisoformat(value[:-1] + "+00:00")


def successful_run(run, workflow, sha):
    require(run.get("path") == workflow and run.get("head_branch") == "main"
            and run.get("head_sha") == sha, f"run identity mismatch for {workflow}")
    attempt = run.get("run_attempt")
    require(type(attempt) is int and attempt > 0, f"invalid run attempt for {workflow}")
    require(run.get("status") == "completed" and run.get("conclusion") == "success",
            f"latest eligible run for {workflow} did not complete successfully")


def collect_jobs(get, endpoint, run, config):
    jobs = []
    names = set()
    required = set(config["required_jobs"]) | {config["completion"]}
    ignored = set(config.get("ignored_jobs", []))
    completions = []
    for job in pages(get, f"{endpoint}/attempts/{run['run_attempt']}/jobs", "jobs"):
        require(job.get("head_sha") == run["head_sha"]
                and type(job.get("run_id")) is int and job["run_id"] == run["id"]
                and type(job.get("run_attempt")) is int
                and job["run_attempt"] == run["run_attempt"], "job identity mismatch")
        name = job.get("name")
        require(isinstance(name, str) and name not in names and name in required | ignored,
                "unexpected or duplicate job name")
        conclusion = job.get("conclusion")
        expected = "skipped" if name in ignored else "success"
        require(job.get("status") == "completed" and conclusion == expected,
                f"job {name} did not complete as expected")
        names.add(name)
        jobs.append({"name": name, "conclusion": conclusion})
        finished = job.get("completed_at")
        if finished is not None or expected != "skipped":
            timestamp(finished)
            completions.append(finished)
    require(required <= names, "missing required jobs")
    return jobs, max(completions)


def latest_run(get, sha, listings, workflow, group, events):
    if workflow not in listings:
        basename = workflow.rsplit("/", 1)[-1]
        listings[workflow] = pages(get, f"actions/workflows/{basename}/runs",
                                   "workflow_runs", branch="main", head_sha=sha)
    eligible = []
    for candidate in listings[workflow]:
        event = candidate.get("event")
        require(isinstance(event, str) and event, "invalid workflow event")
        if event in events:
            eligible.append(candidate)
    require(eligible, f"no eligible run for {group}")
    run = max(eligible, key=lambda row: (timestamp(row.get("created_at")), row["id"]))
    successful_run(run, workflow, sha)
    return run


def collect_runs(get, sha, manifest):
    """Return evidence for the latest eligible run of each release group."""
    require(isinstance(sha, str) and re.fullmatch(r"[0-9a-f]{40}", sha), "invalid SHA")
    require(isinstance(manifest, dict) and isinstance(manifest.get("groups"), dict)
            and manifest["groups"].keys() == EVENTS.keys(), "invalid release groups")
    evidence = []
    selected = []
    listings = {}
    seen_ids = set()
    for group, events in EVENTS.items():
        config = manifest["groups"][group]
        require(isinstance(config, dict), f"invalid configuration for {group}")
        workflow = config.get("workflow")
        require(isinstance(workflow, str) and re.fullmatch(
            r"\.github/workflows/[A-Za-z0-9_.-]+\.ya?ml", workflow
        ), f"invalid workflow for {group}")
        completion = config.get("completion")
        required = config.get("required_jobs")
        ignored = config.get("ignored_jobs", [])
        require(isinstance(required, list) and required and isinstance(ignored, list),
                f"invalid job configuration for {group}")
        names = [completion, *required, *ignored]
        require(all(isinstance(name, str) and name.strip() for name in names)
                and len(set(names)) == len(names), f"invalid job names for {group}")
        run = latest_run(get, sha, listings, workflow, group, events)
        require(run["id"] not in seen_ids, "duplicate selected run ID")
        seen_ids.add(run["id"])
        endpoint = f"actions/runs/{run['id']}"
        jobs, completed_at = collect_jobs(get, endpoint, run, config)
        selected.append((endpoint, run))
        evidence.append({
            "group": group,
            "run": {
                "id": run["id"],
                "run_attempt": run["run_attempt"],
                "head_sha": sha,
                "workflow_path": workflow,
                "status": run["status"],
                "conclusion": run["conclusion"],
            },
            "tested_sha": sha,
            "completed_at": completed_at,
            "jobs": jobs,
        })

    for endpoint, run in selected:
        current = fetch(get, endpoint)
        successful_run(current, run["path"], sha)
        require(type(current.get("id")) is int and current["id"] == run["id"]
                and current["run_attempt"] == run["run_attempt"]
                and current.get("event") == run["event"], "current run identity changed")
    # A new dispatch can supersede a successful run without changing its ID
    # or attempt. Refresh the listings after collecting all the job pages.
    refreshed = {}
    for entry in evidence:
        group = entry["group"]
        run = entry["run"]
        current = latest_run(get, sha, refreshed, run["workflow_path"], group, EVENTS[group])
        require((current["id"], current["run_attempt"]) == (run["id"], run["run_attempt"]),
                "latest eligible run changed")
    return evidence
