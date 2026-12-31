# The list models against the host's Qt; built and run by scripts/check.sh.
TARGET = tst_models
CONFIG += testcase console c++11
CONFIG -= app_bundle
QT = core testlib

SRC = $$PWD/../../src
INCLUDEPATH += $$SRC

SOURCES += tst_models.cpp \
    $$SRC/difflistmodel.cpp \
    $$SRC/roomlistmodel.cpp \
    $$SRC/roomsortmodel.cpp \
    $$SRC/timelinemodel.cpp \
    $$SRC/membermodel.cpp

HEADERS += \
    $$SRC/fileprobe.h \
    $$SRC/difflistmodel.h \
    $$SRC/roomlistmodel.h \
    $$SRC/roomsortmodel.h \
    $$SRC/timelinemodel.h \
    $$SRC/membermodel.h
