#include <QAbstractItemModelTester>
#include <QDateTime>
#include <QJsonArray>
#include <QJsonObject>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QtTest>

#include <random>

#include "fileprobe.h"
#include "membermodel.h"
#include "roomlistmodel.h"
#include "roomsortmodel.h"
#include "timelinemodel.h"

namespace {

QJsonObject op(const char *name, const QJsonObject &rest = QJsonObject())
{
    QJsonObject out = rest;
    out.insert("op", QLatin1String(name));
    return out;
}

void apply(DiffListModel &model, const QJsonObject &operation)
{
    model.applyOperations(QJsonArray { operation });
}

QJsonObject room(const QString &id, const QJsonObject &fields = QJsonObject())
{
    QJsonObject out { { "id", id }, { "name", id }, { "membership", "joined" } };
    for (auto it = fields.begin(); it != fields.end(); ++it) {
        out.insert(it.key(), it.value());
    }
    return out;
}

double at(int day, int hour)
{
    return QDateTime(QDate(2026, 5, day), QTime(hour, 0)).toMSecsSinceEpoch();
}

QJsonObject message(const QString &id, const QString &sender, double stamp, bool own = false,
                    const QJsonArray &readers = QJsonArray())
{
    return QJsonObject { { "id", "row-" + id }, { "eventId", id }, { "kind", "message" }, { "sender", sender },
                         { "timestamp", stamp }, { "own", own }, { "readByUsers", readers } };
}

QStringList column(const QAbstractItemModel &model, int role)
{
    QStringList out;
    for (int i = 0; i < model.rowCount(); ++i) {
        out << model.index(i, 0).data(role).toString();
    }
    return out;
}

} // namespace

class TestModels : public QObject
{
    Q_OBJECT

private slots:
    // --- the diff stream -----------------------------------------------------

    /// Random diffs into the model and into a plain list: the same after each one,
    /// and the signals consistent enough for Qt's own model checker.
    void randomDiffsMatchAPlainList()
    {
        std::mt19937 random(20260501);
        const auto below = [&random](int limit) { return int(random() % unsigned(limit)); };

        RoomListModel model;
        QAbstractItemModelTester tester(&model, QAbstractItemModelTester::FailureReportingMode::QtTest);
        QSignalSpy drift(&model, SIGNAL(outOfStep()));
        QStringList plain;
        int next = 0;
        for (int step = 0; step < 5000; ++step) {
            const QString id = QString::number(next++);
            const int size = plain.size();
            switch (below(size > 40 ? 9 : 7)) {
            case 0:
            case 1: {
                const QString second = QString::number(next++);
                apply(model, op("append", { { "values", QJsonArray { room(id), room(second) } } }));
                plain << id << second;
                break;
            }
            case 2:
            case 3: {
                const int index = below(size + 1);
                apply(model, op("insert", { { "index", index }, { "value", room(id) } }));
                plain.insert(index, id);
                break;
            }
            case 4:
                if (size > 0) {
                    const int index = below(size);
                    apply(model, op("set", { { "index", index }, { "value", room(id) } }));
                    plain[index] = id;
                }
                break;
            case 5:
                if (size > 0) {
                    const int index = below(size);
                    apply(model, op("remove", { { "index", index } }));
                    plain.removeAt(index);
                }
                break;
            case 6:
                if (size > 0) {
                    apply(model, op("popBack"));
                    plain.removeLast();
                }
                break;
            case 7: {
                const int length = below(size + 1);
                apply(model, op("truncate", { { "length", length } }));
                plain = plain.mid(0, length);
                break;
            }
            default:
                apply(model, op("reset", { { "values", QJsonArray { room(id) } } }));
                plain = QStringList { id };
            }
            QCOMPARE(column(model, RoomListModel::IdRole), plain);
        }
        QCOMPARE(drift.count(), 0);
    }

    void aDiffThatDoesNotFitIsDroppedAndReportedOnce()
    {
        RoomListModel model;
        QSignalSpy drift(&model, SIGNAL(outOfStep()));
        apply(model, op("append", { { "values", QJsonArray { room("a") } } }));

        const QList<QJsonObject> wrong {
            op("insert", { { "index", 5 }, { "value", room("x") } }),
            op("insert", { { "index", -1 }, { "value", room("x") } }),
            op("set", { { "index", 1 }, { "value", room("x") } }),
            op("remove", { { "index", 1 } }),
            op("truncate", { { "length", 2 } }),
            op("neverheardof"),
        };
        for (const QJsonObject &operation : wrong) {
            QTest::ignoreMessage(QtWarningMsg, QRegularExpression("diff out of step"));
            apply(model, operation);
            QCOMPARE(column(model, RoomListModel::IdRole), QStringList { "a" });
        }
        QCOMPARE(drift.count(), 1);

        // A reset puts both sides in step; the next drift is news again.
        apply(model, op("reset", { { "values", QJsonArray { room("b") } } }));
        QTest::ignoreMessage(QtWarningMsg, QRegularExpression("diff out of step"));
        apply(model, op("remove", { { "index", 9 } }));
        QCOMPARE(drift.count(), 2);
    }

    void anIdenticalRowRepaintsNothing()
    {
        RoomListModel model;
        apply(model, op("append", { { "values", QJsonArray { room("a") } } }));
        QSignalSpy changed(&model, SIGNAL(dataChanged(QModelIndex,QModelIndex,QVector<int>)));
        apply(model, op("set", { { "index", 0 }, { "value", room("a") } }));
        QCOMPARE(changed.count(), 0);
        apply(model, op("set", { { "index", 0 }, { "value", room("a", { { "unread", 1 } }) } }));
        QCOMPARE(changed.count(), 1);
    }

    void countFollowsTheRows()
    {
        RoomListModel model;
        QSignalSpy count(&model, SIGNAL(countChanged()));
        apply(model, op("append", { { "values", QJsonArray { room("a"), room("b") } } }));
        QCOMPARE(count.count(), 1);
        apply(model, op("clear"));
        QCOMPARE(count.count(), 2);

        apply(model, op("append", { { "values", QJsonArray { room("a") } } }));
        model.clear();
        QCOMPARE(model.count(), 0);
        QEXPECT_FAIL("", "known gap: clear() called directly does not announce the count", Continue);
        QCOMPARE(count.count(), 4);
    }

    // --- unread counts -------------------------------------------------------

    void totalsLeaveOutSpacesInvitationsAndMutedRooms()
    {
        RoomListModel model;
        apply(model, op("reset", { { "values", QJsonArray {
            room("a", { { "unread", 3 } }),
            room("b", { { "unread", 20 }, { "unreadCapped", true } }),
            room("read"),
            room("muted", { { "unread", 5 }, { "muted", true } }),
            room("space", { { "unread", 5 }, { "space", true } }),
            room("invite", { { "unread", 5 }, { "membership", "invited" } }) } } }));
        QCOMPARE(model.unreadRooms(), 2);
        QCOMPARE(model.unreadMessages(), 23);
        QVERIFY(model.unreadCapped());

        model.clearUnread("b");
        QCOMPARE(model.unreadRooms(), 1);
        QCOMPARE(model.unreadMessages(), 3);
        QVERIFY(!model.unreadCapped());

        model.setNotifyMode("a", "mute");
        QCOMPARE(model.unreadRooms(), 0);
        model.setNotifyMode("a", "all");
        QCOMPARE(model.unreadMessages(), 3);

        model.clear();
        QCOMPARE(model.unreadMessages(), 0);
    }

    void whatARoomsNumberCounts()
    {
        const QJsonObject row = room("a", { { "unread", 7 }, { "notified", 2 }, { "mentions", 3 },
                                            { "unreadCapped", true }, { "notifiedCapped", false } });
        QCOMPARE(RoomListModel::counted(row, RoomListModel::CountAll), 7);
        QCOMPARE(RoomListModel::counted(row, RoomListModel::CountNotifying), 3);
        QCOMPARE(RoomListModel::counted(row, RoomListModel::CountNone), 0);
        QVERIFY(RoomListModel::countedCapped(row, RoomListModel::CountAll));
        QVERIFY(!RoomListModel::countedCapped(row, RoomListModel::CountNotifying));

        // Unread with no number: the room is still marked.
        RoomListModel model;
        apply(model, op("append", { { "values", QJsonArray { room("a", { { "unread", 7 } }) } } }));
        QVERIFY(!model.index(0).data(RoomListModel::UncountedRole).toBool());
        model.setCountMode(RoomListModel::CountNotifying);
        QVERIFY(model.index(0).data(RoomListModel::UncountedRole).toBool());
        QCOMPARE(model.unreadRooms(), 0);
    }

    void aMarkSetByHandGoesWithTheCounters()
    {
        RoomListModel model;
        apply(model, op("append", { { "values", QJsonArray { room("a", { { "markedUnread", true } }) } } }));
        model.clearUnread("a");
        QVERIFY(!model.index(0).data(RoomListModel::MarkedUnreadRole).toBool());
    }

    void anUnknownRoomIsNoInvitation()
    {
        RoomListModel model;
        apply(model, op("append", { { "values", QJsonArray { room("in", { { "membership", "invited" } }), room("a") } } }));
        QVERIFY(model.isInvite("in"));
        QVERIFY(!model.isInvite("a"));
        QVERIFY(!model.isInvite("unknown"));
    }

    void theListKeepsItsOrderInsideItsGroups()
    {
        RoomListModel model;
        RoomSortModel sorted;
        sorted.setSourceModel(&model);
        apply(model, op("reset", { { "values", QJsonArray {
            room("low", { { "lowPriority", true }, { "unread", 1 } }), room("c"),
            room("b", { { "unread", 1 } }), room("fav", { { "favourite", true } }), room("a") } } }));
        QCOMPARE(column(sorted, RoomListModel::IdRole), QStringList({ "fav", "c", "b", "a", "low" }));
        sorted.setOrder(true, false);
        QCOMPARE(column(sorted, RoomListModel::IdRole), QStringList({ "fav", "a", "b", "c", "low" }));
        sorted.setOrder(true, true);
        QCOMPARE(column(sorted, RoomListModel::IdRole), QStringList({ "fav", "b", "a", "c", "low" }));

        // Read now: the row moves without a reload.
        model.clearUnread("b");
        QCOMPARE(column(sorted, RoomListModel::IdRole), QStringList({ "fav", "a", "b", "c", "low" }));
    }

    // --- the timeline --------------------------------------------------------

    void aReceiptCountsForEveryOwnMessageAboveIt()
    {
        TimelineModel model;
        apply(model, op("reset", { { "values", QJsonArray {
            message("$1", "@me:example.org", at(1, 10), true),
            message("$2", "@bob:example.org", at(1, 11), false, { "@bob:example.org" }),
            message("$3", "@me:example.org", at(1, 12), true, { "@eve:example.org" }),
            message("$4", "@me:example.org", at(1, 13), true) } } }));
        QCoreApplication::processEvents();
        const auto readers = [&model](int row) { return model.index(row).data(TimelineModel::ReadMarkByRole).toInt(); };
        QCOMPARE(readers(0), 2);
        QCOMPARE(readers(1), 0);
        QCOMPARE(readers(2), 1);
        QCOMPARE(readers(3), 0);

        // Older messages above: the marks stay with their messages.
        apply(model, op("insert", { { "index", 0 }, { "value", message("$0", "@bob:example.org", at(1, 9)) } }));
        QCOMPARE(readers(1), 2);
        QCOMPARE(readers(3), 1);

        // A receipt on its way between two rows takes nothing back.
        apply(model, op("set", { { "index", 3 }, { "value", message("$3", "@me:example.org", at(1, 12), true) } }));
        QCoreApplication::processEvents();
        QCOMPARE(readers(3), 1);
    }

    void aMessageContinuesItsSendersRun()
    {
        TimelineModel model;
        const QString bob = "@bob:example.org";
        apply(model, op("reset", { { "values", QJsonArray {
            message("$1", bob, at(1, 10)),
            message("$2", bob, at(1, 11)),
            QJsonObject { { "id", "s" }, { "kind", "system" }, { "system", "joined" } },
            message("$3", bob, at(1, 12)),
            message("$4", "@eve:example.org", at(1, 13)),
            message("$5", "@eve:example.org", at(2, 9)) } } }));
        QCOMPARE(column(model, TimelineModel::ContinuesFromRole), QStringList({ "", "$1", "", "", "", "" }));
        model.setHiddenSystems(QStringList { "joined" });
        QCOMPARE(column(model, TimelineModel::ContinuesFromRole), QStringList({ "", "$1", "", "$2", "", "" }));
    }

    void eventsAreFoundById()
    {
        TimelineModel model;
        apply(model, op("reset", { { "values", QJsonArray {
            QJsonObject { { "id", "d" }, { "kind", "date" } }, message("$1", "@bob:example.org", at(2, 10)),
            message("$2", "@bob:example.org", at(1, 10)) } } }));
        QCOMPARE(model.indexOfEvent("$2"), 2);
        QCOMPARE(model.indexOfEvent("$9"), -1);
        // A row without an event must not answer to the empty id.
        QCOMPARE(model.indexOfEvent(QString()), -1);
        QCOMPARE(model.oldestTimestamp(), at(1, 10));
    }

    void theRowsOwnThreadCountComesFirst()
    {
        TimelineModel model;
        QJsonObject known = message("$1", "@bob:example.org", at(1, 10));
        known.insert("threadCount", 4);
        apply(model, op("reset", { { "values", QJsonArray { known, message("$2", "@bob:example.org", at(1, 11)) } } }));
        model.setThreadRoots({ { "$1", 2 }, { "$2", 3 } });
        QCOMPARE(model.index(0).data(TimelineModel::ThreadCountRole).toInt(), 4);
        QCOMPARE(model.index(1).data(TimelineModel::ThreadCountRole).toInt(), 3);
    }

    // --- members -------------------------------------------------------------

    void membersChangeInPlace()
    {
        MemberModel model;
        apply(model, op("reset", { { "values", QJsonArray {
            QJsonObject { { "userId", "@a:example.org" }, { "displayName", "A" }, { "power", 100 } },
            QJsonObject { { "userId", "@b:example.org" }, { "power", 0 } } } } }));
        QCOMPARE(column(model, MemberModel::DisplayNameRole), QStringList({ "A", "@b:example.org" }));
        model.setPower("@b:example.org", 50);
        QCOMPARE(model.index(1).data(MemberModel::PowerRole).toInt(), 50);
        model.removeUser("@unknown:example.org");
        QCOMPARE(model.count(), 2);
        model.removeUser("@a:example.org");
        QCOMPARE(column(model, MemberModel::UserIdRole), QStringList { "@b:example.org" });
    }

    /// This answer decides whether a new store key goes over the old one.
    void anUnreadableFileIsNotMissing()
    {
        QTemporaryDir dir;
        const QString file = dir.path() + "/marker";
        QVERIFY(!possiblyThere(file));
        QVERIFY(QFile::link("marker", file));
        QVERIFY(!QFile::exists(file));
        QVERIFY(possiblyThere(file));
        QVERIFY(possiblyThere(dir.path()));
    }
};

QTEST_GUILESS_MAIN(TestModels)
#include "tst_models.moc"
