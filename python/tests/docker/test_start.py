"""Verify demo cleanup without Docker or live processes."""

from contextlib import ExitStack
from subprocess import TimeoutExpired
from unittest.mock import Mock, patch, call

import pytest

from python.mira_tools.docker import start


def test_stop_escalates_after_timeout():
    process = Mock()
    process.poll.return_value = None
    process.wait.side_effect = [TimeoutExpired("app", 4), 0]
    start.stop(process)
    assert process.method_calls == [
        call.poll(), call.terminate(), call.wait(timeout=4), call.kill(), call.wait(),
    ]


def test_failed_readiness_cleans_up_child():
    with patch.object(start.subprocess, "Popen") as spawn, patch.object(start, "healthy", side_effect=OSError):
        process = spawn.return_value
        process.poll.return_value = None
        with pytest.raises(OSError), ExitStack() as stack:
            start.launch(stack, ["demo"], {}, 8080, "/healthz")
        process.terminate.assert_called_once()
        process.wait.assert_called_once_with(timeout=4)
