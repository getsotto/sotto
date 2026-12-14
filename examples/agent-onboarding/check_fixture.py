"""Check delivery of the onboarding fixture without displaying its value."""

import os


if __name__ == "__main__":
    raise SystemExit(
        0 if os.environ.get("SOTTO_ONBOARDING_FIXTURE") == "synthetic-onboarding" else 1
    )
