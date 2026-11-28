#ifndef DRAFTSTORE_H
#define DRAFTSTORE_H

#include <QHash>
#include <QJsonObject>
#include <QObject>
#include <QSet>
#include <QString>

class QTimer;

/// `matrix.drafts`: unsent text per room and per thread. Read from memory at
/// once; written to the core, which keeps it only in an encrypted store.
class DraftStore : public QObject
{
    Q_OBJECT
    Q_PROPERTY(bool persistent READ persistent NOTIFY persistentChanged)

public:
    explicit DraftStore(QObject *parent = nullptr);

    bool persistent() const { return m_persistent; }

    /// What is held in memory; "" where nothing is, or not yet loaded.
    Q_INVOKABLE QString text(const QString &roomId, const QString &threadRoot = QString()) const;
    /// Takes the text now and writes it a moment later; empty removes the draft.
    Q_INVOKABLE void keep(const QString &roomId, const QString &text,
                          const QString &threadRoot = QString());
    /// Asks the core for a kept draft; answered as `loaded` unless typed over.
    Q_INVOKABLE void load(const QString &roomId, const QString &threadRoot = QString());
    /// Writes what is waiting at once: leaving the page, leaving the foreground.
    /// `true` if something went out.
    Q_INVOKABLE bool flush();

    bool deliver(const QString &command, const QJsonObject &data);
    bool deliverError(const QString &command, const QString &code);
    /// Sign-out: the texts are forgotten.
    void clear();

signals:
    void persistentChanged();
    void loaded(const QString &roomId, const QString &threadRoot, const QString &text);
    void commandReady(const QString &command, const QJsonObject &arguments);
    void secretCommandReady(const QString &command, const QJsonObject &arguments,
                            const QString &text);

private:
    static QString key(const QString &roomId, const QString &threadRoot);
    void write(const QString &key);

    QHash<QString, QString> m_texts;
    /// Keys whose text changed since the last write.
    QSet<QString> m_dirty;
    /// Keys the user typed into before a load answered: the load must not win.
    QSet<QString> m_touched;
    QTimer *m_timer = nullptr;
    quint64 m_seq = 0;
    bool m_persistent = true;
};

#endif // DRAFTSTORE_H
