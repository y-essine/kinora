#include "mpv_item.h"

#include <QtCore/QByteArray>
#include <QtCore/QDir>
#include <QtCore/QMetaObject>
#include <QtGui/QGuiApplication>
#include <QtGui/QOpenGLContext>
#include <QtGui/QOpenGLFunctions>
#include <QtGui/qguiapplication_platform.h>
#include <QtOpenGL/QOpenGLFramebufferObject>
#include <QtQuick/QQuickOpenGLUtils>
#include <QtQml/QQmlEngine>
#include <QtQuick/QQuickWindow>

#if defined(Q_OS_LINUX)
#include <qpa/qplatformnativeinterface.h>
#include <wayland-client.h>
#endif

#include <mpv/client.h>
#include <mpv/render_gl.h>

#include <atomic>
#include <clocale>
#include <vector>

// What draws the window, told once (src/perf_bridge.rs): a CPU rasteriser means Light.
extern "C" void kq_perf_renderer(const char *renderer);

void MpvItem::setRenderLimit(int limit)
{
    limit = qMax(0, limit);
    if (limit == m_renderLimit)
        return;
    m_renderLimit = limit;
    Q_EMIT renderLimitChanged();
    update();
}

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

/// An mpv value as QML takes it.
QVariant fromNode(const mpv_node &node)
{
    switch (node.format) {
    case MPV_FORMAT_STRING:
        return QString::fromUtf8(node.u.string);
    case MPV_FORMAT_FLAG:
        return bool(node.u.flag);
    case MPV_FORMAT_INT64:
        return qlonglong(node.u.int64);
    case MPV_FORMAT_DOUBLE:
        return node.u.double_;
    case MPV_FORMAT_NODE_ARRAY: {
        QVariantList list;
        for (int i = 0; i < node.u.list->num; i++)
            list.append(fromNode(node.u.list->values[i]));
        return list;
    }
    case MPV_FORMAT_NODE_MAP: {
        QVariantMap map;
        for (int i = 0; i < node.u.list->num; i++)
            map.insert(QString::fromUtf8(node.u.list->keys[i]), fromNode(node.u.list->values[i]));
        return map;
    }
    default:
        return {};
    }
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
            std::lock_guard lock(m_gate->mutex);
            if (auto *item = m_gate->item)
                QMetaObject::invokeMethod(item, [item] { item->rendererGone(); }, Qt::QueuedConnection);
        }
    }

    QOpenGLFramebufferObject *createFramebufferObject(const QSize &size) override
    {
        if (!m_context)
            createContext();
        // Held to `renderLimit` (Light: no more pixels than the picture has);
        // Qt stretches it over the item.
        QSize drawn = size;
        if (m_limit > 0 && size.height() > m_limit)
            drawn = QSize(qMax(1, size.width() * m_limit / size.height()), m_limit);
        return new QOpenGLFramebufferObject(drawn);
    }

    void synchronize(QQuickFramebufferObject *item) override
    {
        const int limit = static_cast<MpvItem *>(item)->renderLimit();
        if (limit != m_limit) {
            m_limit = limit;
            invalidateFramebufferObject();
        }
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
        // A file waits for this: opened before there is anything to draw into, it has no picture.
        std::lock_guard lock(m_gate->mutex);
        if (auto *item = m_gate->item)
            QMetaObject::invokeMethod(item, [item] { item->rendererReady(); }, Qt::QueuedConnection);
    }

    std::shared_ptr<mpv_handle> m_mpv;
    std::shared_ptr<MpvUpdateGate> m_gate;
    mpv_render_context *m_context = nullptr;
    int m_limit = 0;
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
    // It plays as soon as it has a frame and sound for it, not once a
    // cushion is read; after a stall, half a second is enough to go on.
    mpv_set_option_string(mpv, "cache-pause-initial", "no");
    mpv_set_option_string(mpv, "cache-pause-wait", "0.5");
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
    mpv_observe_property(mpv, 0, "video-params/w", MPV_FORMAT_INT64);
    mpv_observe_property(mpv, 0, "eof-reached", MPV_FORMAT_FLAG);
    mpv_observe_property(mpv, 0, "seeking", MPV_FORMAT_FLAG);
    mpv_observe_property(mpv, 0, "chapter-list", MPV_FORMAT_NODE);
    mpv_observe_property(mpv, 0, "track-list", MPV_FORMAT_NODE);
    mpv_observe_property(mpv, 0, "sid", MPV_FORMAT_INT64);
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
    m_ownFile = false;
    m_waiting = false;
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

void MpvItem::setVideo(bool video)
{
    if (video == m_video)
        return;
    m_video = video;
    mpv_set_property_string(m_mpv.get(), "vid", video ? "auto" : "no");
    Q_EMIT videoChanged();
}

void MpvItem::rendererReady()
{
    m_rendererReady = true;
    if (m_waiting) {
        m_waiting = false;
        open(m_source, m_sound, m_waitingStart);
        return;
    }
    // The renderer went and came back under a file that plays (the scene was
    // rebuilt): mpv dropped the picture with it. Opened again where it was.
    int64_t track = 0;
    if (m_video && m_ownFile && m_fileLoaded && mpv_get_property(m_mpv.get(), "current-tracks/video/id", MPV_FORMAT_INT64, &track) < 0) {
        double at = 0;
        mpv_get_property(m_mpv.get(), "time-pos", MPV_FORMAT_DOUBLE, &at);
        open(m_source, m_sound, at);
    }
}

void MpvItem::rendererGone()
{
    m_rendererReady = false;
}

void MpvItem::setSpeed(double speed)
{
    if (speed == m_speed)
        return;
    m_speed = speed;
    mpv_set_property_async(m_mpv.get(), 0, "speed", MPV_FORMAT_DOUBLE, &speed);
    Q_EMIT speedChanged();
}

void MpvItem::setMuted(bool muted)
{
    if (muted == m_muted)
        return;
    m_muted = muted;
    int flag = muted;
    mpv_set_property_async(m_mpv.get(), 0, "mute", MPV_FORMAT_FLAG, &flag);
    Q_EMIT mutedChanged();
}

void MpvItem::setSubtitle(int id)
{
    if (id == m_subtitle)
        return;
    m_subtitle = id;
    mpv_set_property_string(m_mpv.get(), "sid", id > 0 ? QByteArray::number(id).constData() : "no");
    Q_EMIT subtitleChanged();
}

void MpvItem::load(const QString &video, const QString &audio, double start)
{
    if (m_ended) {
        m_ended = false;
        Q_EMIT endedChanged();
    }
    // (The last file's place is not this one's.)
    m_position = start > 0.5 ? start : 0;
    m_duration = 0;
    Q_EMIT positionChanged();
    Q_EMIT durationChanged();
    m_source = video;
    m_sound = audio;
    m_ownFile = true;
    Q_EMIT sourceChanged();
    // With nothing to draw into yet, mpv would open it without its picture
    // ("No render context set"): it waits for the item's first frame.
    if (m_video && !m_rendererReady) {
        m_waiting = true;
        m_waitingStart = start;
        update();
        return;
    }
    open(video, audio, start);
}

void MpvItem::open(const QString &video, const QString &audio, double start)
{
    auto *mpv = m_mpv.get();
    m_fileLoaded = false;
    // The sound apart from the picture, as YouTube hands them out: a list of
    // one, set as a list so nothing in a link has to be escaped.
    const QByteArray sound = audio.toUtf8();
    mpv_node item;
    item.format = MPV_FORMAT_STRING;
    item.u.string = const_cast<char *>(sound.constData());
    mpv_node_list list{};
    list.num = sound.isEmpty() ? 0 : 1;
    list.values = &item;
    mpv_node files;
    files.format = MPV_FORMAT_NODE_ARRAY;
    files.u.list = &list;
    mpv_set_property(mpv, "audio-files", MPV_FORMAT_NODE, &files);
    mpv_set_property_string(mpv, "start", start > 0.5 ? QByteArray::number(start, 'f', 3).constData() : "none");
    const QByteArray url = video.toUtf8();
    const char *command[] = {"loadfile", url.constData(), nullptr};
    mpv_command_async(mpv, 0, command);
}

void MpvItem::sharpen(const QString &url)
{
    if (!m_ownFile || !m_fileLoaded || url.isEmpty())
        return;
    const QByteArray link = url.toUtf8();
    const char *command[] = {"video-add", link.constData(), "select", nullptr};
    mpv_command_async(m_mpv.get(), 0, command);
}

void MpvItem::stop()
{
    const char *command[] = {"stop", nullptr};
    mpv_command_async(m_mpv.get(), 0, command);
    m_waiting = false;
    m_fileLoaded = false;
    if (!m_source.isEmpty()) {
        m_source.clear();
        Q_EMIT sourceChanged();
    }
}

void MpvItem::scrub(double seconds)
{
    const QByteArray target = QByteArray::number(seconds, 'f', 3);
    const char *command[] = {"seek", target.constData(), "absolute+keyframes", nullptr};
    mpv_command_async(m_mpv.get(), 0, command);
}

void MpvItem::seekBy(double seconds)
{
    const QByteArray by = QByteArray::number(seconds, 'f', 3);
    const char *command[] = {"seek", by.constData(), "relative+exact", nullptr};
    mpv_command_async(m_mpv.get(), 0, command);
}

void MpvItem::frameStep(bool back)
{
    const char *command[] = {back ? "frame-back-step" : "frame-step", nullptr};
    mpv_command_async(m_mpv.get(), 0, command);
}

void MpvItem::addSubtitle(const QString &url, const QString &title, const QString &lang)
{
    const QByteArray file = url.toUtf8(), name = title.toUtf8(), code = lang.toUtf8();
    const char *command[] = {"sub-add", file.constData(), "select", name.constData(), code.constData(), nullptr};
    mpv_command_async(m_mpv.get(), 0, command);
}

void MpvItem::setOption(const QString &name, const QString &value)
{
    mpv_set_property_string(m_mpv.get(), name.toUtf8().constData(), value.toUtf8().constData());
}

bool MpvItem::saveFrame(const QString &path)
{
    const QByteArray file = path.toUtf8();
    const char *command[] = {"screenshot-to-file", file.constData(), "video", nullptr};
    const int result = mpv_command(m_mpv.get(), command);
    if (result < 0)
        qWarning("Watch: the frame was not saved by mpv: %s", mpv_error_string(result));
    return result >= 0;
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
            m_fileLoaded = true;
            Q_EMIT loaded();
            break;
        case MPV_EVENT_PLAYBACK_RESTART:
            Q_EMIT playbackRestarted();
            break;
        case MPV_EVENT_END_FILE: {
            auto *end = static_cast<mpv_event_end_file *>(event->data);
            // (A file that replaces this one has already been asked for: its own "loaded" follows.)
            if (end->reason != MPV_END_FILE_REASON_REDIRECT)
                m_fileLoaded = false;
            if (end->reason == MPV_END_FILE_REASON_ERROR)
                Q_EMIT failed(QString::fromUtf8(mpv_error_string(end->error)));
            break;
        }
        case MPV_EVENT_PROPERTY_CHANGE: {
            auto *property = static_cast<mpv_event_property *>(event->data);
            const QByteArrayView name(property->name);
            if (property->format == MPV_FORMAT_NONE) {
                // No subtitle track is "no", which is no number.
                if (name == "sid" && m_subtitle != 0) {
                    m_subtitle = 0;
                    Q_EMIT subtitleChanged();
                }
                break;
            }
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
            } else if (name == "video-params/w") {
                m_videoWidth = int(*static_cast<int64_t *>(property->data));
                Q_EMIT videoWidthChanged();
            } else if (name == "eof-reached") {
                m_ended = *static_cast<int *>(property->data);
                Q_EMIT endedChanged();
            } else if (name == "seeking") {
                m_seeking = *static_cast<int *>(property->data);
                Q_EMIT seekingChanged();
            } else if (name == "chapter-list") {
                m_chapters = fromNode(*static_cast<mpv_node *>(property->data)).toList();
                Q_EMIT chaptersChanged();
            } else if (name == "track-list") {
                QVariantList subtitles;
                const QVariantList tracks = fromNode(*static_cast<mpv_node *>(property->data)).toList();
                for (const QVariant &entry : tracks) {
                    const QVariantMap track = entry.toMap();
                    if (track.value("type").toString() == QLatin1String("sub"))
                        subtitles.append(QVariantMap{{"id", track.value("id")},
                                                     {"title", track.value("title")},
                                                     {"lang", track.value("lang")},
                                                     {"external", track.value("external")}});
                }
                if (subtitles != m_subtitles) {
                    m_subtitles = subtitles;
                    Q_EMIT subtitlesChanged();
                }
            } else if (name == "sid") {
                m_subtitle = int(*static_cast<int64_t *>(property->data));
                Q_EMIT subtitleChanged();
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
    inhibit(false);
    if (m_window)
        m_window->removeEventFilter(this);
    m_window = window;
    if (m_window) {
        m_window->installEventFilter(this);
        // Once, on the render thread with the context current: what draws
        // (llvmpipe is the CPU). Told for the first window only.
        static std::atomic<bool> told{false};
        if (!told.load()) {
            auto connection = std::make_shared<QMetaObject::Connection>();
            *connection = QObject::connect(m_window, &QQuickWindow::beforeRendering, m_window, [connection] {
                if (told.exchange(true))
                    return;
                if (auto *context = QOpenGLContext::currentContext()) {
                    const auto *renderer = reinterpret_cast<const char *>(context->functions()->glGetString(GL_RENDERER));
                    kq_perf_renderer(renderer ? renderer : "");
                }
                QObject::disconnect(*connection);
            }, Qt::DirectConnection);
        }
    }
    update();
    inhibit(m_keepAwake);
    emit windowChanged();
}

WindowExposure::~WindowExposure()
{
    inhibit(false);
}

void WindowExposure::setKeepAwake(bool keep)
{
    if (keep == m_keepAwake)
        return;
    m_keepAwake = keep;
    inhibit(keep);
    emit keepAwakeChanged();
}

#if defined(Q_OS_LINUX)
namespace {

// Wayland's idle-inhibit-unstable-v1, written out: two interfaces with three
// requests between them are not worth a generated file.
extern const wl_interface idleInhibitorInterface;
const wl_interface *noTypes[] = {nullptr};
const wl_interface *createInhibitorTypes[] = {&idleInhibitorInterface, &wl_surface_interface};
const wl_message idleManagerRequests[] = {
    {"destroy", "", noTypes},
    {"create_inhibitor", "no", createInhibitorTypes},
};
const wl_interface idleManagerInterface = {"zwp_idle_inhibit_manager_v1", 1, 2, idleManagerRequests, 0, nullptr};
const wl_message idleInhibitorRequests[] = {{"destroy", "", noTypes}};
const wl_interface idleInhibitorInterface = {"zwp_idle_inhibitor_v1", 1, 1, idleInhibitorRequests, 0, nullptr};

void idleGlobal(void *data, wl_registry *registry, uint32_t name, const char *interface, uint32_t)
{
    auto **manager = static_cast<wl_proxy **>(data);
    if (!*manager && qstrcmp(interface, idleManagerInterface.name) == 0)
        *manager = static_cast<wl_proxy *>(wl_registry_bind(registry, name, &idleManagerInterface, 1));
}

void idleGlobalGone(void *, wl_registry *, uint32_t) {}

/// The compositor's idle-inhibit manager, looked up once; null when it has none
/// (or the app is not on Wayland). Asked on a queue of its own, so nothing of
/// Qt's is dispatched under it.
wl_proxy *idleManager(wl_display *display)
{
    static wl_proxy *manager = nullptr;
    static bool looked = false;
    if (looked)
        return manager;
    looked = true;
    wl_event_queue *queue = wl_display_create_queue(display);
    auto *wrapped = static_cast<wl_display *>(wl_proxy_create_wrapper(display));
    wl_proxy_set_queue(reinterpret_cast<wl_proxy *>(wrapped), queue);
    wl_registry *registry = wl_display_get_registry(wrapped);
    wl_proxy_wrapper_destroy(wrapped);
    static const wl_registry_listener listener = {idleGlobal, idleGlobalGone};
    wl_registry_add_listener(registry, &listener, &manager);
    wl_display_roundtrip_queue(display, queue);
    wl_registry_destroy(registry);
    // (The queue lives as long as the manager that was bound on it.)
    if (!manager)
        wl_event_queue_destroy(queue);
    return manager;
}

} // namespace
#endif

void WindowExposure::inhibit(bool on)
{
#if defined(Q_OS_LINUX)
    if (!qGuiApp || (!on && !m_inhibitor))
        return;
    auto *wayland = qGuiApp->nativeInterface<QNativeInterface::QWaylandApplication>();
    if (!wayland || qEnvironmentVariableIsSet("KQ_NO_INHIBIT"))
        return;
    if (m_inhibitor) {
        auto *held = static_cast<wl_proxy *>(m_inhibitor);
        wl_proxy_marshal_flags(held, 0, nullptr, wl_proxy_get_version(held), WL_MARSHAL_FLAG_DESTROY);
        m_inhibitor = nullptr;
    }
    if (on && m_window) {
        auto *surface = static_cast<wl_surface *>(QGuiApplication::platformNativeInterface()->nativeResourceForWindow("surface", m_window));
        if (wl_proxy *manager = surface ? idleManager(wayland->display()) : nullptr)
            m_inhibitor = wl_proxy_marshal_flags(manager, 1, &idleInhibitorInterface, wl_proxy_get_version(manager), 0, nullptr, surface);
    }
    wl_display_flush(wayland->display());
#else
    Q_UNUSED(on);
#endif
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
        case QEvent::PlatformSurface:
            // The window's surface goes (hidden) or is new (shown again): the
            // inhibitor was for the old one.
            QMetaObject::invokeMethod(this, [this] { inhibit(m_keepAwake && m_window && m_window->isVisible()); }, Qt::QueuedConnection);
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

LiveReload::LiveReload(QObject *parent) : QObject(parent)
{
    m_dir = qEnvironmentVariable("KQ_QML_DIR");
    if (m_dir.isEmpty() || !qEnvironmentVariableIsSet("KQ_LIVE"))
        return;
    m_watcher = new QFileSystemWatcher(this);
    // An editor writes a file in several steps: one reload once it is quiet.
    m_settle.setSingleShot(true);
    m_settle.setInterval(150);
    connect(&m_settle, &QTimer::timeout, this, [this] {
        arm();
        m_clock.start();
        Q_EMIT changed();
    });
    connect(m_watcher, &QFileSystemWatcher::fileChanged, this, [this] { m_settle.start(); });
    connect(m_watcher, &QFileSystemWatcher::directoryChanged, this, [this] { m_settle.start(); });
    arm();
    qInfo("qml live reload: watching %s", qPrintable(m_dir));
}

/// Watches the folder and every QML file in it. Called again after each
/// change: an editor that saves by replacing the file leaves the old one
/// watched (and gone), and new files appear.
void LiveReload::arm()
{
    QStringList wanted{m_dir};
    const QDir dir(m_dir);
    for (const QString &name : dir.entryList({QStringLiteral("*.qml"), QStringLiteral("qmldir")}, QDir::Files))
        wanted.append(dir.filePath(name));
    const QStringList have = m_watcher->files() + m_watcher->directories();
    for (const QString &path : wanted) {
        if (!have.contains(path))
            m_watcher->addPath(path);
    }
}

void LiveReload::clear()
{
    if (auto *engine = qmlEngine(this))
        engine->clearComponentCache();
}

void LiveReload::finished(const QString &error)
{
    if (error.isEmpty())
        qInfo("qml reloaded in %lld ms", static_cast<long long>(m_clock.isValid() ? m_clock.elapsed() : 0));
    else
        qWarning("qml reload failed: %s", qPrintable(error));
}
