(() => {
    if (window !== window.top) return;

    let port;
    let target;
    let serial = 0;
    let pending = false;
    let geometry;
    const edited = new WeakSet();
    const filled = new WeakMap();
    const selector = 'input[type="password" i], input[autocomplete~="username" i]';
    const sizes = new ResizeObserver(schedule);

    function visible(input) {
        if (input.disabled || input.readOnly || !input.isConnected || !input.getClientRects().length) return false;

        const style = getComputedStyle(input);
        return style.visibility === "visible" && style.opacity !== "0";
    }

    function token(input) {
        return input.autocomplete.toLowerCase().split(/\s+/).at(-1);
    }

    function crossOriginSubmit(button) {
        return button?.hasAttribute("formaction") && new URL(button.formAction).origin !== location.origin;
    }

    function fields(input, submitting) {
        const form = input.form;
        if (form && new URL(form.action || location.href, document.baseURI).origin !== location.origin) return;

        const inputs = Array.from(form ? form.elements : document.querySelectorAll("input"))
            .filter(el => el instanceof HTMLInputElement && el.form === form
                && ["text", "email", "tel", "password"].includes(el.type)
                && !/^(one-time-code|cc-.*)$/.test(token(el)) && visible(el));
        const passwords = inputs.filter(el => el.type === "password");
        if (!passwords.length) {
            const username = inputs.find(el => token(el) === "username");
            if (username) return { username, form };

            return;
        }

        const password = passwords.find(el => token(el) === "current-password") || passwords[0];
        if (!submitting && (token(password) === "new-password" || passwords.length > 1 && token(password) !== "current-password")) return;
        if (submitting && (passwords.length > 2 || passwords.some(el => el.value !== password.value))) return;

        const names = inputs.slice(0, inputs.indexOf(password))
            .filter(el => ["text", "email", "tel"].includes(el.type));
        const username = names.find(el => token(el) === "username")
            || names.find(el => el.type === "email") || names.at(-1);

        return { username, password, form };
    }

    function connect() {
        if (!port) {
            port = browser.runtime.connect();
            port.onMessage.addListener(fill);
            port.onDisconnect.addListener(() => { port = target = undefined; });
        }

        return port;
    }

    function cancel() {
        if (!target) return;

        target = undefined;
        geometry = undefined;
        sizes.disconnect();
        connect().postMessage({ kind: "cancel" });
    }

    // Report viewport fractions so browser zoom and display scaling cancel out.
    function bounds(pair) {
        const a = (pair.username || pair.password).getBoundingClientRect();
        const b = (pair.password || pair.username).getBoundingClientRect();
        let bottom = Math.max(a.bottom, b.bottom);
        // Leave the sign-in button accessible when the picker has to go below.
        for (const control of pair.form?.elements || []) {
            if (control.type !== "submit" || !visible(control)) continue;

            const rect = control.getBoundingClientRect();
            if (rect.top >= b.bottom && rect.top < b.bottom + 140) {
                bottom = Math.max(bottom, rect.bottom);
            }
        }

        return [
            Math.min(a.left, b.left) / innerWidth, Math.min(a.top, b.top) / innerHeight,
            Math.max(a.right, b.right) / innerWidth, bottom / innerHeight
        ];
    }

    function candidate(input) {
        if (!(input instanceof HTMLInputElement) || !input.isConnected) return;
        const pair = fields(input, false);
        if (pair && (input === pair.username || input === pair.password)) return { ...pair, input };
    }

    function discover() {
        const focused = candidate(document.activeElement);
        if (focused) return focused;
        if (target) {
            const current = candidate(target.input);
            if (current) return current;
        }

        for (const input of document.querySelectorAll(selector)) {
            const pair = candidate(input);
            if (pair) return pair;
        }
    }

    function canAutofill({ form, username, password }) {
        const field = password || username;
        if (field.value || edited.has(field) || filled.has(field)) return false;
        if (form && Array.from(form.elements).some(crossOriginSubmit)) return false;
        if (!username) return true;

        // A username-first form can add its password field later.
        return !edited.has(username) && (!username.value || filled.has(username));
    }

    function selection({ username, password }) {
        const field = password || username;
        const id = filled.get(field);
        if (!field.value || username && filled.get(username) !== id) return;

        return id;
    }

    function refresh(reopen = false) {
        if (!innerWidth || !innerHeight) return;
        if (document.hidden) return cancel();

        const pair = discover();
        if (!pair) return cancel();

        const rect = bounds(pair);
        const autofill = canAutofill(pair);
        const id = selection(pair);
        const same = target && target.password === pair.password && target.username === pair.username
            && target.form === pair.form;
        if (same && !reopen && target.filled === id && target.autofill === autofill
            && rect.every((n, i) => n === geometry[i])) return;

        if (!same) {
            sizes.disconnect();
            for (const node of [pair.form, pair.username, pair.password]) {
                if (node) sizes.observe(node);
            }
        }

        if (!same || reopen) ++serial;
        target = { ...pair, serial, autofill, filled: id };
        geometry = rect;
        connect().postMessage({ kind: "offer", serial, usernameOnly: !pair.password,
            passwordOnly: !pair.username, bounds: rect, autofill, filled: id });
    }

    function schedule() {
        if (pending) return;

        pending = true;
        requestAnimationFrame(() => {
            pending = false;
            refresh();
        });
    }

    function focus(event) {
        if (event.isTrusted && candidate(event.target)) refresh(true);
    }

    function setValue(input, value) {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(input, value);
        input.dispatchEvent(new Event("input", { bubbles: true }));
        input.dispatchEvent(new Event("change", { bubbles: true }));
    }

    function fill(message) {
        const pair = target;
        if (!pair || pair.serial !== message.serial || document.hidden) return;

        const valid = () => {
            const current = fields(pair.input, false);

            return target === pair && current && current.form === pair.form && current.password === pair.password
                && current.username === pair.username;
        };

        if (!valid()) return schedule();
        if (message.automatic) {
            if (!canAutofill(pair)) return schedule();
            if (pair.username?.value && pair.username.value !== message.username) return;
        }

        if (pair.username && pair.username.value !== message.username) {
            setValue(pair.username, message.username);
            if (!valid() || pair.username.value !== message.username) return schedule();
        }

        if (pair.password) {
            if (message.password == null || message.automatic && pair.password.value) return schedule();

            setValue(pair.password, message.password);
            if (!valid() || pair.password.value !== message.password) return schedule();
            if (pair.username && pair.username.value !== message.username) return schedule();
        }

        for (const field of [pair.username, pair.password]) {
            if (!field) continue;

            edited.delete(field);
            filled.set(field, message.id);
        }

        refresh();
    }

    function submit(input, button) {
        const pair = fields(input, true);
        if (!pair) return;
        if (crossOriginSubmit(button)) return;

        const id = selection(pair);
        if (id == null && !edited.has(pair.password || pair.username)) return;

        const username = pair.username?.value || "";
        if (username.length > 1024) return;
        if (!pair.password) {
            connect().postMessage({ kind: "username", username });

            return;
        }

        if (id != null) {
            if (target?.password === pair.password) {
                connect().postMessage({ kind: "used", serial: target.serial });
            }

            return;
        }

        if (!pair.password.value || pair.password.value.length > 16384) return;

        edited.delete(pair.password);
        connect().postMessage({ kind: "submit", username, password: pair.password.value, bounds: bounds(pair) });
    }

    document.addEventListener("focusin", focus, true);
    document.addEventListener("reset", schedule, true);
    document.addEventListener("input", event => {
        const field = event.target;
        if (!(field instanceof HTMLInputElement)) return;

        if (filled.delete(field)) schedule();
        if (!event.isTrusted) return;

        edited.add(field);
        if (field === target?.username || field === target?.password) schedule();
        if (field.type === "password" || token(field) === "username") connect();
    }, true);
    document.addEventListener("submit", event => {
        if (!event.isTrusted || !(event.target instanceof HTMLFormElement)) return;

        const input = Array.from(event.target.elements).find(el =>
            el instanceof HTMLInputElement && (el.type === "password" || token(el) === "username"));
        if (input) submit(input, event.submitter);
    }, true);
    document.addEventListener("click", event => {
        if (!event.isTrusted) return;

        focus(event);
        const button = event.target.closest?.("button, input[type=submit], input[type=button]");
        if (!button || button.form && button.type === "submit") return;
        if (!/sign\s*in|log\s*in|sign\s*up|register|continue/i.test(button.innerText || button.value)) return;

        submit(button, button);
    }, true);
    new MutationObserver(changes => {
        if (pending) return;
        if (target) return schedule();

        for (const change of changes) {
            const nodes = change.type === "attributes" ? [change.target] : change.addedNodes;
            for (const node of nodes) {
                if (node.nodeType === 1 && (node.matches(selector) || node.querySelector(selector))) {
                    return schedule();
                }
            }
        }
    }).observe(document, {
        childList: true, subtree: true, attributes: true,
        attributeFilter: ["type", "autocomplete", "hidden", "style", "class", "action", "formaction", "disabled", "readonly"]
    });
    function reposition() {
        if (target) schedule();
    }

    document.addEventListener("scroll", reposition, true);
    document.addEventListener("load", reposition, true);
    document.addEventListener("transitionend", reposition, true);
    document.addEventListener("visibilitychange", schedule);
    window.addEventListener("resize", schedule);
    window.addEventListener("pageshow", schedule);
    window.addEventListener("pagehide", cancel);
    document.addEventListener("DOMContentLoaded", schedule);
    schedule();
})();
