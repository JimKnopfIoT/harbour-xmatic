#ifndef FILEPROBE_H
#define FILEPROBE_H

#include <QFile>
#include <QString>

#include <cerrno>
#include <sys/stat.h>

/// False only where the file is certainly missing. `QFile::exists` says false
/// for "could not look" as well, and here that answer replaces a store key.
inline bool possiblyThere(const QString &path)
{
    struct stat info;
    return ::stat(QFile::encodeName(path).constData(), &info) == 0 || errno != ENOENT;
}

#endif
