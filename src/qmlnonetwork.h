#ifndef QMLNONETWORK_H
#define QMLNONETWORK_H

#include <QNetworkAccessManager>
#include <QQmlNetworkAccessManagerFactory>

/// The QML engine fetches nothing from the network: every picture and file it
/// shows is local or comes from an image provider, and the core does the fetching.
/// A remote address that reaches an `Image` or styled text is then a failed load,
/// not a request that tells some server who is reading.
class QmlNoNetwork : public QQmlNetworkAccessManagerFactory
{
public:
    QNetworkAccessManager *create(QObject *parent) override
    {
        auto *manager = new QNetworkAccessManager(parent);
        manager->setNetworkAccessible(QNetworkAccessManager::NotAccessible);
        return manager;
    }
};

#endif
