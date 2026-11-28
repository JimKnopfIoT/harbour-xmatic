#include "draftstore.h"

#include "secretpayload.h"

#include <QTimer>

namespace {

// Long enough not to write per keystroke, short enough that a killed app loses little.
const int writeDelayMs = 1500;

}

DraftStore::DraftStore(QObject *parent)
    : QObject(parent)
    , m_timer(new QTimer(this))
{
    m_timer->setSingleShot(true);
    m_timer->setInterval(writeDelayMs);
    connect(m_timer, &QTimer::timeout, this, [this]() { flush(); });
}

QString DraftStore::key(const QString &roomId, const QString &threadRoot)
{
    return roomId + QLatin1Char('\n') + threadRoot;
}

QString DraftStore::text(const QString &roomId, const QString &threadRoot) const
{
    return m_texts.value(key(roomId, threadRoot));
}

void DraftStore::keep(const QString &roomId, const QString &text, const QString &threadRoot)
{
    if (roomId.isEmpty()) {
        return;
    }
    const QString k = key(roomId, threadRoot);
    m_touched.insert(k);
    if (m_texts.value(k) == text) {
        return;
    }
    // The old value is wiped, not merely dropped: it is message text nobody sent.
    if (m_texts.contains(k)) {
        SecretPayload::wipe(m_texts[k]);
    }
    if (text.isEmpty()) {
        m_texts.remove(k);
    } else {
        // A deep copy: the caller's string belongs to the field and keeps changing.
        m_texts.insert(k, QString(text.constData(), text.size()));
    }
    if (m_persistent) {
        m_dirty.insert(k);
        m_timer->start();
    }
}

void DraftStore::load(const QString &roomId, const QString &threadRoot)
{
    if (roomId.isEmpty() || !m_persistent) {
        return;
    }
    const QString k = key(roomId, threadRoot);
    if (m_texts.contains(k) || m_touched.contains(k)) {
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    if (!threadRoot.isEmpty()) {
        arguments.insert(QStringLiteral("threadRoot"), threadRoot);
    }
    emit commandReady(QStringLiteral("draft.load"), arguments);
}

bool DraftStore::flush()
{
    m_timer->stop();
    if (!m_persistent) {
        m_dirty.clear();
        return false;
    }
    const QSet<QString> dirty = m_dirty;
    m_dirty.clear();
    for (const QString &k : dirty) {
        write(k);
    }
    return !dirty.isEmpty();
}

void DraftStore::write(const QString &k)
{
    const int split = k.indexOf(QLatin1Char('\n'));
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), k.left(split));
    const QString threadRoot = k.mid(split + 1);
    if (!threadRoot.isEmpty()) {
        arguments.insert(QStringLiteral("threadRoot"), threadRoot);
    }
    arguments.insert(QStringLiteral("seq"), static_cast<double>(++m_seq));
    emit secretCommandReady(QStringLiteral("draft.save"), arguments, m_texts.value(k));
}

bool DraftStore::deliver(const QString &command, const QJsonObject &data)
{
    if (command == QLatin1String("draft.save")) {
        return true;
    }
    if (command != QLatin1String("draft.load")) {
        return false;
    }
    const QString roomId = data.value(QStringLiteral("roomId")).toString();
    const QString threadRoot = data.value(QStringLiteral("threadRoot")).toString();
    const QString text = data.value(QStringLiteral("text")).toString();
    const QString k = key(roomId, threadRoot);
    // Typed over while the store was asked: what is on screen is newer.
    if (text.isEmpty() || m_touched.contains(k) || m_texts.contains(k)) {
        return true;
    }
    m_texts.insert(k, text);
    emit loaded(roomId, threadRoot, text);
    return true;
}

bool DraftStore::deliverError(const QString &command, const QString &code)
{
    if (!command.startsWith(QLatin1String("draft."))) {
        return false;
    }
    // A store without encryption keeps nothing; from here on memory only.
    if (code == QLatin1String("unencrypted") && m_persistent) {
        m_persistent = false;
        m_dirty.clear();
        emit persistentChanged();
    }
    return true;
}

void DraftStore::clear()
{
    m_timer->stop();
    // Not wiped: a page still on the stack may share a buffer with its field.
    m_texts.clear();
    m_dirty.clear();
    m_touched.clear();
    if (!m_persistent) {
        m_persistent = true;
        emit persistentChanged();
    }
}
