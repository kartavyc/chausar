#include "../src/quit_guard.h"
#include <assert.h>

static void two_presses_confirm_once(void) {
    QuitGuard guard = {0};
    assert(quit_guard_press(&guard, 10.0, false) == QuitGuardHint);
    assert(quit_guard_press(&guard, 11.5, false) == QuitGuardConfirm);
    assert(quit_guard_press(&guard, 11.6, true) == QuitGuardIgnore);
    assert(quit_guard_press(&guard, 11.7, false) == QuitGuardHint);
}

static void a_held_key_never_confirms_or_extends_the_window(void) {
    QuitGuard guard = {0};
    assert(quit_guard_press(&guard, 9.9, true) == QuitGuardIgnore);
    assert(quit_guard_press(&guard, 10.0, false) == QuitGuardHint);
    assert(quit_guard_press(&guard, 11.9, true) == QuitGuardIgnore);
    assert(quit_guard_press(&guard, 12.0, false) == QuitGuardHint);
    assert(quit_guard_press(&guard, 14.5, true) == QuitGuardIgnore);
    assert(quit_guard_press(&guard, 14.6, false) == QuitGuardHint);
}

static void a_reset_requires_two_new_presses(void) {
    QuitGuard guard = {0};
    assert(quit_guard_press(&guard, 10.0, false) == QuitGuardHint);
    quit_guard_reset(&guard);
    assert(quit_guard_press(&guard, 10.1, true) == QuitGuardIgnore);
    assert(quit_guard_press(&guard, 10.2, false) == QuitGuardHint);
    assert(quit_guard_press(&guard, 10.3, false) == QuitGuardConfirm);
}

int main(void) {
    two_presses_confirm_once();
    a_held_key_never_confirms_or_extends_the_window();
    a_reset_requires_two_new_presses();
}
