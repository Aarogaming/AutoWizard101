"""Native-to-Python session smoke fixture. Runs the real session loop with a fake client; cannot
import or attach to a game client."""

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import w101_ui_session as session  # noqa: E402


class FakeClient:
    async def open(self):
        pass

    async def loading(self):
        return False

    async def tree(self):
        return dict(
            complete=True,
            nodes=[
                dict(
                    index=0,
                    parent=None,
                    name="WorldView",
                    visible=True,
                    enabled=True,
                    text=None,
                )
            ],
            readBytes=96,
        )

    async def close(self):
        pass


if __name__ == "__main__":
    session.run_session(
        sys.stdin.buffer,
        sys.stdout,
        lambda _: FakeClient(),
        lambda _: True,
        lambda: False,
        lambda: None,
    )
