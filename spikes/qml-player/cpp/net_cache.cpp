#include "net_cache.h"

#include <QtNetwork/QNetworkAccessManager>
#include <QtNetwork/QNetworkDiskCache>
#include <QtNetwork/QNetworkRequest>
#include <QtQml/QQmlEngine>
#include <QtQml/QQmlNetworkAccessManagerFactory>

namespace {

// Pictures are named after what they show (a video id, a cover's hash) and do
// not change: one that is on disk is used without asking again.
class KeepingManager : public QNetworkAccessManager
{
public:
    using QNetworkAccessManager::QNetworkAccessManager;

protected:
    QNetworkReply *createRequest(Operation operation, const QNetworkRequest &original, QIODevice *data) override
    {
        if (operation != GetOperation)
            return QNetworkAccessManager::createRequest(operation, original, data);
        QNetworkRequest request(original);
        request.setAttribute(QNetworkRequest::CacheLoadControlAttribute, QNetworkRequest::PreferCache);
        return QNetworkAccessManager::createRequest(operation, request, data);
    }
};

class KeepingFactory : public QQmlNetworkAccessManagerFactory
{
public:
    explicit KeepingFactory(const QString &dir) : m_dir(dir) {}

    QNetworkAccessManager *create(QObject *parent) override
    {
        auto *manager = new KeepingManager(parent);
        auto *cache = new QNetworkDiskCache(manager);
        cache->setCacheDirectory(m_dir);
        cache->setMaximumCacheSize(qint64(256) * 1024 * 1024);
        manager->setCache(cache);
        return manager;
    }

private:
    QString m_dir;
};

} // namespace

void kqInstallImageCacheFor(QObject *object, const QString &dir)
{
    QQmlEngine *engine = qmlEngine(object);
    if (!engine || engine->networkAccessManagerFactory() || dir.isEmpty())
        return;
    // The engine does not own its factory; it lives as long as the process.
    engine->setNetworkAccessManagerFactory(new KeepingFactory(dir));
}
