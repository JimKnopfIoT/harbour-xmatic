#ifndef SECRETPAYLOAD_H
#define SECRETPAYLOAD_H

#include <QByteArray>
#include <QJsonObject>
#include <QString>

/// A command with one secret field, serialised without a QJson copy of the
/// secret: the plain fields go through QJsonDocument, the secret is escaped
/// straight into one pre-sized buffer the caller wipes.
namespace SecretPayload {

/// `{"<field>":"<secret>",<plain fields>}`. Capacity is reserved up front, so
/// no reallocation leaves a fragment behind.
QByteArray build(const QJsonObject &plain, const char *field, const QString &secret);

/// Overwrites the buffer in place; the compiler may not drop the writes.
void wipe(QByteArray &bytes);

/// Overwrites the characters of every holder of this string's buffer. A static
/// buffer (a literal, the empty string) is left alone.
void wipe(const QString &secret);

}

#endif // SECRETPAYLOAD_H
