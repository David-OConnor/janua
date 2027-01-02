// Only the extension background page can talk to Janua.
const host = browser.runtime.connectNative("org.janua.passwords");
const requests = new Map();
const firstSteps = new Map();
let next = 0;

host.onMessage.addListener(({ request, id, automatic, username, password }) => {
    const reply = requests.get(request);
    if (!reply) return;

    if (automatic && reply.passwordOnly) {
        const step = firstSteps.get(reply.port.sender.tab.id);
        if (step?.origin === reply.port.sender.origin && step.username !== username) return;
    }

    reply.port.postMessage({ id, automatic, username, password, serial: reply.serial });
});

browser.runtime.onConnect.addListener(port => {
    const sender = port.sender;
    if (!sender.tab || sender.frameId !== 0 || sender.origin !== new URL(sender.url).origin) return;

    const view = sender.tab.id;
    const origin = sender.origin;
    let request;

    function cancel() {
        if (!requests.delete(request)) return;

        host.postMessage({ kind: "cancel", view, origin, request });
    }

    port.onDisconnect.addListener(cancel);
    port.onMessage.addListener(message => {
        if (message.kind === "cancel") {
            cancel();
        } else if (message.kind === "offer") {
            if (requests.get(request)?.serial !== message.serial) {
                requests.delete(request);
                request = ++next;
                requests.set(request, { port, serial: message.serial, passwordOnly: message.passwordOnly });
            }
            host.postMessage({ kind: "offer", view, origin, request,
                username_only: message.usernameOnly, bounds: message.bounds,
                autofill: message.autofill, filled: message.filled });
        } else if (message.kind === "used" && requests.get(request)?.serial === message.serial) {
            firstSteps.delete(view);
            host.postMessage({ kind: "used", view, origin, request });
        } else if (message.kind === "username") {
            // A username-first sign-in may navigate to a separate password form.
            const step = { origin, username: message.username };
            firstSteps.set(view, step);
            setTimeout(() => {
                if (firstSteps.get(view) === step) firstSteps.delete(view);
            }, 120000);
        } else if (message.kind === "submit") {
            const step = firstSteps.get(view);
            firstSteps.delete(view);
            const username = message.username || (step?.origin === origin ? step.username : "");
            host.postMessage({ kind: "submit", view, origin, username, password: message.password, bounds: message.bounds });
        }
    });
});
