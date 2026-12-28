#ifndef CHAUSAR_QUIT_GUARD_H
#define CHAUSAR_QUIT_GUARD_H

#include <stdbool.h>

#define QUIT_GUARD_SECONDS 2.0

typedef struct {
    bool armed;
    double deadline;
} QuitGuard;

typedef enum {
    QuitGuardIgnore,
    QuitGuardHint,
    QuitGuardConfirm,
} QuitGuardAction;

static inline void quit_guard_reset(QuitGuard *guard) {
    guard->armed = false;
}

static inline QuitGuardAction quit_guard_press(QuitGuard *guard, double now, bool repeat) {
    if (repeat) return QuitGuardIgnore;
    if (guard->armed && now < guard->deadline) {
        quit_guard_reset(guard);
        return QuitGuardConfirm;
    }
    *guard = (QuitGuard){ .armed = true, .deadline = now + QUIT_GUARD_SECONDS };
    return QuitGuardHint;
}

#endif
