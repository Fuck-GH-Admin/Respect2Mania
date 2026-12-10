#!/usr/bin/env bash
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")"
if [[ ! -x .venv/bin/python ]]; then
    if command -v uv >/dev/null; then
        uv venv --python 3.13 .venv
    else
        python3 -m venv .venv
    fi
fi
if ! .venv/bin/python -c 'import UnityPy, PIL, PySide6.QtWidgets, miniaudio, av' 2>/dev/null; then
    if command -v uv >/dev/null; then
        uv pip install --python .venv/bin/python -r requirements.txt
    else
        .venv/bin/python -m pip install -r requirements.txt
    fi
fi
exec .venv/bin/python app.py "$@"
