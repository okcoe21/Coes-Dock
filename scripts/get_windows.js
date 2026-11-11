try {
    let wins = workspace_windowList();
    let act = workspace_activeWindow();
    let res = [];
    for (let i = 0; i < wins.length; i++) {
        let w = wins[i];
        if (!w) continue;
        if (w.skipTaskbar) continue;
        if (!w.normalWindow && !w.dialog) continue;

        let cls = w.resourceClass ? w.resourceClass.toString() : "";
        if (!cls || cls === "plasmashell" || cls === "gjs-console" || cls === "krunner" || cls === "kscreenlocker_greet" || cls === "curved-sidebar") {
            continue;
        }

        let isAct = false;
        if (act && w.internalId && act.internalId && w.internalId.toString() === act.internalId.toString()) {
            isAct = true;
        }

        res.push({
            wid: w.internalId ? w.internalId.toString() : "",
            class: cls,
            active: isAct,
            minimized: w.minimized === true,
            title: w.caption ? w.caption.toString() : ""
        });
    }
    output_result(JSON.stringify(res));
} catch (e) {
    output_result("[]");
}
