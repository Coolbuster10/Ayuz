// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Coolbuster10. Part of the Ayuz fork, added 2026-12-29.

import Clutter from 'gi://Clutter';
import GObject from 'gi://GObject';

let count = 0;
let signals = [];
let screenIsPainted = false;

function connect() {
    signals = [
        global.stage.connect('before-paint', () => (screenIsPainted = true)),
        global.stage.connect('after-paint', () => (screenIsPainted = false)),
    ];
}

function disconnect() {
    signals.forEach(id => global.stage.disconnect(id));
    screenIsPainted = false;
}

/**
 * Its children are visible on the screen, but not in screenshots: those are
 * painted in between, without these signals.
 */
export const ScreenOnly = GObject.registerClass(
class AyuzScreenOnly extends Clutter.Actor {
    constructor(params) {
        super(params);
        if (count++ === 0)
            connect();
        this.connect('destroy', () => {
            if (--count === 0)
                disconnect();
        });
    }

    vfunc_paint(context) {
        if (screenIsPainted)
            super.vfunc_paint(context);
    }
});
