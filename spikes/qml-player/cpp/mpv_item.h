#pragma once

#include <QtCore/QPointer>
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

    Q_INVOKABLE void seek(double seconds);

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
    void loaded();
    void playbackRestarted();
    void failed(const QString &message);

private:
    void drainEvents();

    std::shared_ptr<mpv_handle> m_mpv;
    std::shared_ptr<MpvUpdateGate> m_gate;
    QString m_source;
    QString m_hwdec;
    bool m_paused = false;
    bool m_buffering = false;
    double m_volume = 100;
    double m_position = 0;
    double m_duration = 0;
    double m_cached = 0;
    int m_dropped = 0;
    int m_videoHeight = 0;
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

public:
    explicit WindowExposure(QObject *parent = nullptr) : QObject(parent) {}

    QQuickWindow *window() const { return m_window; }
    void setWindow(QQuickWindow *window);
    bool exposed() const { return m_exposed; }

Q_SIGNALS:
    void windowChanged();
    void exposedChanged();

protected:
    bool eventFilter(QObject *watched, QEvent *event) override;

private:
    void update();

    QPointer<QQuickWindow> m_window;
    bool m_exposed = true;
};
