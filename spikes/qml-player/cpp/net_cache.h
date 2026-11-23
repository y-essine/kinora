#pragma once

#include <QtCore/QObject>
#include <QtCore/QString>

// Gives the QML engine `object` lives in a network stack that keeps what it
// downloads (covers, thumbnails) in `dir` and reads it from there first, so
// pictures seen before appear without a request. Does nothing when the
// engine already has one, or when the object is not in an engine yet.
void kqInstallImageCacheFor(QObject *object, const QString &dir);

template <typename T>
void kqInstallImageCache(T &object, const QString &dir)
{
    kqInstallImageCacheFor(&object, dir);
}
