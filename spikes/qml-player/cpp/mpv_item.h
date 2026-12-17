#pragma once

#include <QtCore/QElapsedTimer>
#include <QtCore/QFileSystemWatcher>
#include <QtCore/QPointer>
#include <QtCore/QTimer>
#include <QtCore/QVariant>
#include <QtQml/qqmlregistration.h>
#include <QtQuick/QQuickFramebufferObject>
#include <QtQuick/QQuickWindow>

#include <memory>
#include <mutex>

struct mpv_handle;

/// Lets mpv's render thread ask for a repaint without outliving the item.
struct MpvUpdateGate {
    std::mutex mutex;
    class MpvItem *item = nullptr;
};

/// One video deck: libmpv drawing into a Qt Quick item.
class MpvItem : public QQuickFramebufferObject {
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(QString source READ source WRITE setSource NOTIFY sourceChanged)
    Q_PROPERTY(bool paused READ paused WRITE setPaused NOTIFY pausedChanged)
    Q_PROPERTY(double volume READ volume WRITE setVolume NOTIFY volumeChanged)
    Q_PROPERTY(double position READ position NOTIFY positionChanged)
    Q_PROPERTY(double duration READ duration NOTIFY durationChanged)
    Q_PROPERTY(bool buffering READ buffering NOTIFY bufferingChanged)
    Q_PROPERTY(double cached READ cached NOTIFY cachedChanged)
    Q_PROPERTY(QString hwdec READ hwdec NOTIFY hwdecChanged)
    Q_PROPERTY(int droppedFrames READ droppedFrames NOTIFY droppedFramesChanged)
    Q_PROPERTY(int videoHeight READ videoHeight NOTIFY videoHeightChanged)
    // What a video player needs on top of a deck (Watch mode).
    Q_PROPERTY(bool video READ video WRITE setVideo NOTIFY videoChanged)
    Q_PROPERTY(double speed READ speed WRITE setSpeed NOTIFY speedChanged)
    Q_PROPERTY(bool muted READ muted WRITE setMuted NOTIFY mutedChanged)
    Q_PROPERTY(bool ended READ ended NOTIFY endedChanged)
    Q_PROPERTY(bool seeking READ seeking NOTIFY seekingChanged)
    Q_PROPERTY(int videoWidth READ videoWidth NOTIFY videoWidthChanged)
    Q_PROPERTY(QVariantList chapters READ chapters NOTIFY chaptersChanged)
    Q_PROPERTY(QVariantList subtitles READ subtitles NOTIFY subtitlesChanged)
    Q_PROPERTY(int subtitle READ subtitle WRITE setSubtitle NOTIFY subtitleChanged)
    /// The tallest picture mpv draws (0: the item's own size); Qt stretches it
    /// over the item. Light holds it to the video's own height.
    Q_PROPERTY(int renderLimit READ renderLimit WRITE setRenderLimit NOTIFY renderLimitChanged)

public:
    explicit MpvItem(QQuickItem *parent = nullptr);
    ~MpvItem() override;

    Renderer *createRenderer() const override;

    QString source() const { return m_source; }
    void setSource(const QString &source);
    bool paused() const { return m_paused; }
    void setPaused(bool paused);
    double volume() const { return m_volume; }
    void setVolume(double volume);
    double position() const { return m_position; }
    double duration() const { return m_duration; }
    bool buffering() const { return m_buffering; }
    double cached() const { return m_cached; }
    QString hwdec() const { return m_hwdec; }
    int droppedFrames() const { return m_dropped; }
    int videoHeight() const { return m_videoHeight; }
    bool video() const { return m_video; }
    void setVideo(bool video);
    double speed() const { return m_speed; }
    void setSpeed(double speed);
    bool muted() const { return m_muted; }
    void setMuted(bool muted);
    bool ended() const { return m_ended; }
    bool seeking() const { return m_seeking; }
    int videoWidth() const { return m_videoWidth; }
    /// The file's own chapters: { title, time } each.
    QVariantList chapters() const { return m_chapters; }
    /// The subtitle tracks there are: { id, title, lang, external } each.
    QVariantList subtitles() const { return m_subtitles; }
    /// The subtitle track that shows; 0 for none.
    int subtitle() const { return m_subtitle; }
    void setSubtitle(int id);
    int renderLimit() const { return m_renderLimit; }
    void setRenderLimit(int limit);

    Q_INVOKABLE void seek(double seconds);
    /// Plays `video` from `start` seconds, with `audio` (a link or a file;
    /// empty when the video carries its own sound) as its sound.
    Q_INVOKABLE void load(const QString &video, const QString &audio, double start);
    /// Lets go of what plays: nothing is shown or fetched any more.
    /// Swaps the picture for a sharper one of the same video (`url`) while
    /// it plays: it is opened beside, then takes over where the play is; the
    /// sound never stops.
    Q_INVOKABLE void sharpen(const QString &url);
    Q_INVOKABLE void stop();
    /// To the nearest keyframe: fast enough to follow a drag.
    Q_INVOKABLE void scrub(double seconds);
    Q_INVOKABLE void seekBy(double seconds);
    /// One frame on, or back; the player stays paused.
    Q_INVOKABLE void frameStep(bool back);
    /// Adds a subtitle file or link and shows it.
    Q_INVOKABLE void addSubtitle(const QString &url, const QString &title, const QString &lang);
    /// Sets any mpv property by name (`user-agent`, `panscan`, `hls-bitrate`, ...).
    Q_INVOKABLE void setOption(const QString &name, const QString &value);
    /// Writes the picture that shows now to `path` (its extension picks the
    /// format), as the video has it: no captions, no controls, its own size.
    /// Whether it was written.
    Q_INVOKABLE bool saveFrame(const QString &path);
    /// The renderer exists, or is gone (told by the render thread, queued). A
    /// file asked for before there is one waits for it: without something to
    /// draw into, mpv opens a file without its picture.
    void rendererReady();
    void rendererGone();

Q_SIGNALS:
    void sourceChanged();
    void pausedChanged();
    void volumeChanged();
    void positionChanged();
    void durationChanged();
    void bufferingChanged();
    void cachedChanged();
    void hwdecChanged();
    void droppedFramesChanged();
    void videoHeightChanged();
    void videoChanged();
    void speedChanged();
    void mutedChanged();
    void endedChanged();
    void seekingChanged();
    void videoWidthChanged();
    void chaptersChanged();
    void subtitlesChanged();
    void subtitleChanged();
    void renderLimitChanged();
    void loaded();
    void playbackRestarted();
    void failed(const QString &message);

private:
    void drainEvents();
    void open(const QString &video, const QString &audio, double start);

    std::shared_ptr<mpv_handle> m_mpv;
    std::shared_ptr<MpvUpdateGate> m_gate;
    QString m_source;
    // The sound beside `m_source` (see `load`), and a file that waits for the renderer.
    QString m_sound;
    bool m_rendererReady = false;
    bool m_waiting = false;
    double m_waitingStart = 0;
    bool m_fileLoaded = false;
    // The file was opened with `load` (a video with its picture), not as a deck's `source`.
    bool m_ownFile = false;
    QString m_hwdec;
    bool m_paused = false;
    bool m_buffering = false;
    double m_volume = 100;
    double m_position = 0;
    double m_duration = 0;
    double m_cached = 0;
    int m_dropped = 0;
    int m_videoHeight = 0;
    int m_videoWidth = 0;
    bool m_video = false;
    bool m_muted = false;
    bool m_ended = false;
    bool m_seeking = false;
    double m_speed = 1;
    int m_subtitle = 0;
    int m_renderLimit = 0;
    QVariantList m_chapters;
    QVariantList m_subtitles;
};

/// Whether the compositor shows a window: false once it is on another
/// workspace, covered or minimised (Wayland tells the application so, and Qt
/// answers with an expose event). Qt stops drawing then; this lets QML stop
/// everything else that only exists to be seen.
class WindowExposure : public QObject {
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(QQuickWindow *window READ window WRITE setWindow NOTIFY windowChanged)
    Q_PROPERTY(bool exposed READ exposed NOTIFY exposedChanged)
    /// While set, the window asks the compositor not to dim or lock the screen
    /// (Wayland's idle-inhibit; a video plays). Desktops without that protocol
    /// are asked over D-Bus instead (`src/idle.rs`).
    Q_PROPERTY(bool keepAwake READ keepAwake WRITE setKeepAwake NOTIFY keepAwakeChanged)

public:
    explicit WindowExposure(QObject *parent = nullptr) : QObject(parent) {}
    ~WindowExposure() override;

    QQuickWindow *window() const { return m_window; }
    void setWindow(QQuickWindow *window);
    bool exposed() const { return m_exposed; }
    bool keepAwake() const { return m_keepAwake; }
    void setKeepAwake(bool keep);

Q_SIGNALS:
    void windowChanged();
    void exposedChanged();
    void keepAwakeChanged();

protected:
    bool eventFilter(QObject *watched, QEvent *event) override;

private:
    void update();

    void inhibit(bool on);

    QPointer<QQuickWindow> m_window;
    bool m_exposed = true;
    bool m_keepAwake = false;
    // The compositor's idle inhibitor for the window, while one is held (a `wl_proxy`).
    void *m_inhibitor = nullptr;
};

/// Development: the QML is read from a folder (`KQ_QML_DIR`) and `KQ_LIVE` is
/// set, so a saved file shows without a restart. Watches the folder, waits a
/// moment for the save to finish, then says `changed`; the screen that can be
/// rebuilt lets go of its objects, calls `clear` and builds itself again from
/// the files, then calls `finished`. Without `KQ_LIVE` it does nothing at all.
class LiveReload : public QObject {
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(bool enabled READ enabled CONSTANT)

public:
    explicit LiveReload(QObject *parent = nullptr);

    bool enabled() const { return m_watcher != nullptr; }
    /// Forgets every compiled component, so the next one made is read from its file.
    Q_INVOKABLE void clear();
    /// Says how it went on stderr: "qml reloaded in N ms", or the error.
    Q_INVOKABLE void finished(const QString &error);

Q_SIGNALS:
    void changed();

private:
    void arm();

    QFileSystemWatcher *m_watcher = nullptr;
    QString m_dir;
    QTimer m_settle;
    QElapsedTimer m_clock;
};
