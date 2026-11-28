#include "secretpayload.h"

#include <QJsonDocument>

namespace {

const char hexDigits[] = "0123456789abcdef";

void appendEscaped(QByteArray &out, uint code)
{
    if (code == '"' || code == '\\') {
        out.append('\\');
        out.append(char(code));
    } else if (code < 0x20) {
        out.append("\\u00", 4);
        out.append(hexDigits[(code >> 4) & 0xf]);
        out.append(hexDigits[code & 0xf]);
    } else if (code < 0x80) {
        out.append(char(code));
    } else if (code < 0x800) {
        out.append(char(0xc0 | (code >> 6)));
        out.append(char(0x80 | (code & 0x3f)));
    } else if (code < 0x10000) {
        out.append(char(0xe0 | (code >> 12)));
        out.append(char(0x80 | ((code >> 6) & 0x3f)));
        out.append(char(0x80 | (code & 0x3f)));
    } else {
        out.append(char(0xf0 | (code >> 18)));
        out.append(char(0x80 | ((code >> 12) & 0x3f)));
        out.append(char(0x80 | ((code >> 6) & 0x3f)));
        out.append(char(0x80 | (code & 0x3f)));
    }
}

}

QByteArray SecretPayload::build(const QJsonObject &plain, const char *field, const QString &secret)
{
    const QByteArray rest = QJsonDocument(plain).toJson(QJsonDocument::Compact);
    const int fieldLength = int(qstrlen(field));
    QByteArray out;
    // Six bytes per UTF-16 unit is the worst case (\u00XX); a pair is four.
    out.reserve(rest.size() + fieldLength + 6 * secret.size() + 8);
    out.append("{\"", 2);
    out.append(field, fieldLength);
    out.append("\":\"", 3);
    const ushort *units = secret.utf16();
    const int count = secret.size();
    for (int i = 0; i < count; ++i) {
        uint code = units[i];
        if (QChar::isHighSurrogate(code) && i + 1 < count && QChar::isLowSurrogate(units[i + 1])) {
            code = QChar::surrogateToUcs4(ushort(code), units[i + 1]);
            ++i;
        } else if (QChar::isSurrogate(code)) {
            code = 0xfffd;
        }
        appendEscaped(out, code);
    }
    out.append('"');
    if (rest.size() > 2) {
        out.append(',');
        out.append(rest.constData() + 1, rest.size() - 1);
    } else {
        out.append('}');
    }
    return out;
}

void SecretPayload::wipe(QByteArray &bytes)
{
    if (bytes.isEmpty() || bytes.isSharedWith(QByteArray())) {
        return;
    }
    volatile char *data = bytes.data();
    for (int i = 0; i < bytes.size(); ++i) {
        data[i] = 0;
    }
}

void SecretPayload::wipe(const QString &secret)
{
    QString &unsafe = const_cast<QString &>(secret);
    if (unsafe.isEmpty() || unsafe.data_ptr()->ref.isStatic()) {
        return;
    }
    // Deliberately no detach: every sharer of this buffer is a copy of the secret.
    volatile ushort *data = const_cast<ushort *>(secret.utf16());
    for (int i = 0; i < secret.size(); ++i) {
        data[i] = 0;
    }
}
