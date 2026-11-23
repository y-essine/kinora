#include "mpv_item.h"

#include <QtCore/QByteArray>
#include <QtCore/QMetaObject>
#include <QtGui/QGuiApplication>
#include <QtGui/QOpenGLContext>
#include <QtGui/qguiapplication_platform.h>
#include <QtOpenGL/QOpenGLFramebufferObject>
#include <QtQuick/QQuickOpenGLUtils>
#include <QtQuick/QQuickWindow>

#include <mpv/client.h>
#include <mpv/render_gl.h>

#include <clocale>
#include <vector>

extern "C" void kq_setup()
{
    // libmpv's embedding API draws with OpenGL.
    QQuickWindow::setGraphicsApi(QSGRendererInterface::OpenGL);
}

// The media controls call these from their own thread.
extern "C" void kq_raise()
{
    if (auto *app = QCoreApplication::instance())
        QMetaObject::invokeMethod(app, [] {
            for (auto *window : QGuiApplication::topLevelWindows()) {
                window->show();
                window->raise();
                window->requestActivate();
            }
        }, Qt::QueuedConnection);
}

extern "C" void kq_quit()
{
    if (auto *app = QCoreApplication::instance())
        QMetaObject::invokeMethod(app, [] { QCoreApplication::quit(); }, Qt::QueuedConnection);
}

namespace {

void *procAddress(void *, const char *name)
{
    auto *context = QOpenGLContext::currentContext();
    return context ? reinterpret_cast<void *>(context->getProcAddress(name)) : nullptr;
}

void requestUpdate(void *data)
{
    auto *gate = static_cast<MpvUpdateGate *>(data);
    std::lock_guard lock(gate->mutex);
    if (auto *item = gate->item)
        QMetaObject::invokeMethod(item, [item] { item->update(); }, Qt::QueuedConnection);
}

class MpvRenderer final : public QQuickFramebufferObject::Renderer {
public:
    MpvRenderer(std::shared_ptr<mpv_handle> mpv, std::shared_ptr<MpvUpdateGate> gate)
        : m_mpv(std::move(mpv)), m_gate(std::move(gate))
    {
    }

    ~MpvRenderer() override
    {
        if (m_context) {
            mpv_render_context_set_update_callback(m_context, nullptr, nullptr);
            mpv_render_context_free(m_context);
        }
    }

    QOpenGLFramebufferObject *createFramebufferObject(const QSize &size) override
    {
        if (!m_context)
            createContext();
        return new QOpenGLFramebufferObject(size);
    }

    void render() override
    {
        if (!m_context)
            return;
        auto *target = framebufferObject();
        mpv_opengl_fbo fbo{static_cast<int>(target->handle()), target->width(), target->height(), 0};
        int flip = 0;
        // Decks share Qt's render thread: one waiting for its frame's display
        // time would make the other miss frames during a crossfade.
        int block = 0;
        mpv_render_param params[] = {
            {MPV_RENDER_PARAM_OPENGL_FBO, &fbo},
            {MPV_RENDER_PARAM_FLIP_Y, &flip},
            {MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME, &block},
            {MPV_RENDER_PARAM_INVALID, nullptr},
        };
        mpv_render_context_render(m_context, params);
        QQuickOpenGLUtils::resetOpenGLState();
    }

private:
    void createContext()
    {
        mpv_opengl_init_params gl{procAddress, nullptr};
        const char *api = MPV_RENDER_API_TYPE_OPENGL;
        std::vector<mpv_render_param> params{
            {MPV_RENDER_PARAM_API_TYPE, const_cast<char *>(api)},
            {MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, &gl},
        };
#if defined(Q_OS_LINUX)
        // Needed for zero-copy hardware decoding on Wayland.
        if (auto *wayland = qGuiApp->nativeInterface<QNativeInterface::QWaylandApplication>())
            params.push_back({MPV_RENDER_PARAM_WL_DISPLAY, wayland->display()});
#endif
        params.push_back({MPV_RENDER_PARAM_INVALID, nullptr});
        if (mpv_render_context_create(&m_context, m_mpv.get(), params.data()) < 0) {
            qWarning("mpv: could not create the render context");
            m_context = nullptr;
            return;
        }
        mpv_render_context_set_update_callback(m_context, requestUpdate, m_gate.get());
    }

    std::shared_ptr<mpv_handle> m_mpv;
    std::shared_ptr<MpvUpdateGate> m_gate;
    mpv_render_context *m_context = nullptr;
};

} // namespace

MpvItem::MpvItem(QQuickItem *parent)
    : QQuickFramebufferObject(parent), m_gate(std::make_shared<MpvUpdateGate>())
{
    // libmpv refuses to start with any other numeric locale.
    std::setlocale(LC_NUMERIC, "C");
    m_gate->item = this;
    m_mpv.reset(mpv_create(), mpv_terminate_destroy);
    if (!m_mpv.get())
        qFatal("mpv: could not create a player");

    auto *mpv = m_mpv.get();
    mpv_set_option_string(mpv, "vo", "libmpv");
    // Cheap scaling and no extra render passes: the least GPU per frame.
    mpv_set_option_string(mpv, "profile", qEnvironmentVariable("KQ_MPV_PROFILE", "fast").toUtf8().constData());
    mpv_set_option_string(mpv, "hwdec", "auto-safe");
    mpv_set_option_string(mpv, "terminal", "no");
    mpv_set_option_string(mpv, "idle", "yes");
    mpv_set_option_string(mpv, "keep-open", "yes");
    mpv_set_option_string(mpv, "cache", "yes");
    mpv_set_option_string(mpv, "demuxer-max-bytes", "48MiB");
    // Read 45 s ahead at most, so a paused deck doesn't keep downloading.
    mpv_set_option_string(mpv, "cache-secs", "45");
    mpv_set_option_string(mpv, "hls-bitrate", "max");
    // Prepared manifests are local files that point at https streams.
    mpv_set_option_string(mpv, "demuxer-lavf-o",
                          "protocol_whitelist=[file,http,https,tcp,tls,crypto,data],"
                          "allowed_extensions=[ALL],extension_picky=0");
    if (qEnvironmentVariableIsSet("KQ_NO_AUDIO"))
        mpv_set_option_string(mpv, "ao", "null");
    if (qEnvironmentVariableIsSet("KQ_AUDIO")
        || (!qEnvironmentVariableIsSet("KQ_TEST") && !qEnvironmentVariableIsSet("KQ_VIDEO")))
        mpv_set_option_string(mpv, "vid", "no");
    if (const QByteArray log = qgetenv("KQ_MPV_LOG"); !log.isEmpty()) {
        static int deck = 0;
        mpv_set_option_string(mpv, "log-file", (log + "." + QByteArray::number(deck++)).constData());
    }
    if (mpv_initialize(mpv) < 0)
        qFatal("mpv: could not initialize");

    mpv_observe_property(mpv, 0, "time-pos", MPV_FORMAT_DOUBLE);
    mpv_observe_property(mpv, 0, "duration", MPV_FORMAT_DOUBLE);
    mpv_observe_property(mpv, 0, "paused-for-cache", MPV_FORMAT_FLAG);
    mpv_observe_property(mpv, 0, "demuxer-cache-duration", MPV_FORMAT_DOUBLE);
    mpv_observe_property(mpv, 0, "hwdec-current", MPV_FORMAT_STRING);
    mpv_observe_property(mpv, 0, "frame-drop-count", MPV_FORMAT_INT64);
    mpv_observe_property(mpv, 0, "video-params/h", MPV_FORMAT_INT64);
    mpv_set_wakeup_callback(
        mpv,
        [](void *self) {
            auto *item = static_cast<MpvItem *>(self);
            QMetaObject::invokeMethod(item, [item] { item->drainEvents(); }, Qt::QueuedConnection);
        },
        this);
}

MpvItem::~MpvItem()
{
    mpv_set_wakeup_callback(m_mpv.get(), nullptr, nullptr);
    std::lock_guard lock(m_gate->mutex);
    m_gate->item = nullptr;
}

QQuickFramebufferObject::Renderer *MpvItem::createRenderer() const
{
    return new MpvRenderer(m_mpv, m_gate);
}

void MpvItem::setSource(const QString &source)
{
    if (source == m_source)
        return;
    m_source = source;
    const QByteArray url = source.toUtf8();
    const char *command[] = {"loadfile", url.constData(), nullptr};
    mpv_command_async(m_mpv.get(), 0, command);
    Q_EMIT sourceChanged();
}

void MpvItem::setPaused(bool paused)
{
    if (paused == m_paused)
        return;
    m_paused = paused;
    int flag = paused;
    mpv_set_property_async(m_mpv.get(), 0, "pause", MPV_FORMAT_FLAG, &flag);
    Q_EMIT pausedChanged();
}

void MpvItem::setVolume(double volume)
{
    if (volume == m_volume)
        return;
    m_volume = volume;
    mpv_set_property_async(m_mpv.get(), 0, "volume", MPV_FORMAT_DOUBLE, &volume);
    Q_EMIT volumeChanged();
}

void MpvItem::seek(double seconds)
{
    const QByteArray target = QByteArray::number(seconds, 'f', 3);
    const char *command[] = {"seek", target.constData(), "absolute", nullptr};
    mpv_command_async(m_mpv.get(), 0, command);
}

void MpvItem::drainEvents()
{
    while (true) {
        mpv_event *event = mpv_wait_event(m_mpv.get(), 0);
        if (event->event_id == MPV_EVENT_NONE)
            return;
        switch (event->event_id) {
        case MPV_EVENT_FILE_LOADED:
            Q_EMIT loaded();
            break;
        case MPV_EVENT_PLAYBACK_RESTART:
            Q_EMIT playbackRestarted();
            break;
        case MPV_EVENT_END_FILE: {
            auto *end = static_cast<mpv_event_end_file *>(event->data);
            if (end->reason == MPV_END_FILE_REASON_ERROR)
                Q_EMIT failed(QString::fromUtf8(mpv_error_string(end->error)));
            break;
        }
        case MPV_EVENT_PROPERTY_CHANGE: {
            auto *property = static_cast<mpv_event_property *>(event->data);
            const QByteArrayView name(property->name);
            if (property->format == MPV_FORMAT_NONE)
                break;
            if (name == "time-pos") {
                m_position = *static_cast<double *>(property->data);
                Q_EMIT positionChanged();
            } else if (name == "duration") {
                m_duration = *static_cast<double *>(property->data);
                Q_EMIT durationChanged();
            } else if (name == "paused-for-cache") {
                m_buffering = *static_cast<int *>(property->data);
                Q_EMIT bufferingChanged();
            } else if (name == "demuxer-cache-duration") {
                m_cached = *static_cast<double *>(property->data);
                Q_EMIT cachedChanged();
            } else if (name == "hwdec-current") {
                m_hwdec = QString::fromUtf8(*static_cast<char **>(property->data));
                Q_EMIT hwdecChanged();
            } else if (name == "frame-drop-count") {
                m_dropped = int(*static_cast<int64_t *>(property->data));
                Q_EMIT droppedFramesChanged();
            } else if (name == "video-params/h") {
                m_videoHeight = int(*static_cast<int64_t *>(property->data));
                Q_EMIT videoHeightChanged();
            }
            break;
        }
        default:
            break;
        }
    }
}

void WindowExposure::setWindow(QQuickWindow *window)
{
    if (window == m_window)
        return;
    if (m_window)
        m_window->removeEventFilter(this);
    m_window = window;
    if (m_window)
        m_window->installEventFilter(this);
    update();
    emit windowChanged();
}

bool WindowExposure::eventFilter(QObject *watched, QEvent *event)
{
    if (watched == m_window.data()) {
        switch (event->type()) {
        case QEvent::Expose:
        case QEvent::Show:
        case QEvent::Hide:
        case QEvent::WindowStateChange:
            // Asked after the window has handled it, once the event is through.
            QMetaObject::invokeMethod(this, [this] { update(); }, Qt::QueuedConnection);
            break;
        default:
            break;
        }
    }
    return false;
}

void WindowExposure::update()
{
    // A window that is not on screen yet counts as seen: it is about to be.
    const bool exposed = !m_window || !m_window->isVisible() || m_window->isExposed();
    if (exposed == m_exposed)
        return;
    m_exposed = exposed;
    emit exposedChanged();
}
