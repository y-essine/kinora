# Qt Quick player spike

A throwaway test of the proposed Kinora stack: a QML UI, `kinora-core` through
`cxx-qt`, and one libmpv player per deck.

Needs Qt 6.12 (Quick, OpenGL), libmpv and, for YouTube IDs, `kinora-prepare` on
the `PATH`.

```sh
cargo build
PATH="$PWD/../../extras:$PATH" KQ_TEST=VIDEO_A,VIDEO_B ./target/debug/kinora-qml-spike
```

`KQ_TEST` takes two YouTube IDs or absolute paths. It prepares both, plays the
first, seeks, crossfades to the second and prints one `KQ_RESULT` JSON line.
Set `KQ_NO_AUDIO=1` for a silent run and `QT_FORCE_STDERR_LOGGING=1` if the
result goes to the system journal instead of the terminal.
