# Web Save As · reproduction notes

**Resolved in Exodus 0.1.0.** The [browser checks](../web.md#build-and-check) cover cancellation, failure, edits during a pending save and reading back a finished write. The notes below document revision `a43fc36`.

**Original finding.** The browser app at that revision could report success and drop its unsaved-change protection before a file was written. One cancellation is enough to reproduce the problem. A person who closes the tab at that point risks losing their edits.

Tested locally with Chrome for Testing, project revision `a43fc36`, the bundled example and simulated file handles. No user project or real destination was involved. This test checks the app's response to browser events. It does not assert that a particular browser will display its own confirmation dialog.

## Observations

| Event | Edited dot in title | App prevented a synthetic beforeunload | Writes | Successful closes |
| --- | --- | --- | ---: | ---: |
| Book2, Sheet1, A1 changed from 80 to 81 | Yes | Yes | 0 | 0 |
| Save As picker still waiting | No | No | 0 | 0 |
| Picker cancelled | No | No | 0 | 0 |
| A1 changed again to 83 | Yes | Yes | 0 | 0 |
| Save requested, stream close still waiting | No | No | 1 | 0 |
| Stream close resolved | No | No | 1 | 1 |

The canvas painted “Saved to launched.opju” during both pending operations. The initial edited title was “• launched.opju · Exodus”. The filename was the name of the test handle. The last row is the first point in this sequence where a saved claim is justified.

## Reproduce with the existing harness

1. Build the web app as in [the web guide](../web.md). Use a temporary copy of [web-check.mjs](../../tools/web-check.mjs) beside the original so its relative root resolves. In the launch-queue case, keep the simulated handle and initial edit. Insert this diagnostic immediately after the `web-edited.png` shot, before the original Ctrl+S. The names refer to the harness at the tested revision.
2. Run the temporary copy using the same Chrome and Bun setup as the standard check. The logged guard should stay true through cancellation. Preserve the original test of the delivered bytes.

```js
const observe = async (label) => {
  await settle();
  console.log(label, await evaluate(`(() => {
    const event = new Event("beforeunload", { cancelable: true });
    dispatchEvent(event);
    return JSON.stringify({
      title: document.title,
      guard: event.defaultPrevented,
      writes: window.__lwritten.length,
      closes: window.__lclosed
    });
  })()`));
  await shot(label + ".png");
};

await evaluate(`(() => {
  window.showSaveFilePicker = () => new Promise((resolve, reject) => {
    window.cancelTestPicker = () => reject(new DOMException("cancel", "AbortError"));
  });
})()`);
await observe("edited");
await saveAs();
await waitFor(() => evaluate("!!window.cancelTestPicker"), "pending picker");
await observe("pending-picker");
await evaluate("window.cancelTestPicker()");
await observe("cancelled-picker");
await click(851, 624, 2);
await settle();
await cdp("Input.insertText", { text: "83" });
await key("Enter", "Enter", 13, 0);
await observe("edited-again");
```

3. To distinguish write from close, replace the launch handle's `close` method in that temporary copy with the following code.

```js
close: async () => {
  await new Promise(resolve => { window.finishTestClose = resolve; });
  window.__lclosed++;
},
```

4. Just after the original Ctrl+S, before the existing wait for `__lclosed > 0`, add the following checks.

```js
await waitFor(() => evaluate("!!window.finishTestClose"), "pending close");
await observe("pending-close");
await evaluate("window.finishTestClose()");
await observe("closed");
```

## Acceptance criteria

The edited dot and close guard stay on through both waits and after cancellation. Cancel keeps the previous target, bytes and undo history. Save success names the confirmed destination only after a successful close. A later edit keeps its own dirty state, even when an earlier write finishes. Permission denial, write rejection, close rejection and a fallback download each have an explicit outcome. Run the successful and cancelled paths independently so a second edit cannot conceal the first failure.

[Return to the plan](README.md)
