"""Scoped AT-SPI compatibility bridge. Input/output only over stdio JSON."""
import hashlib
import json
import sys

def fail(code, message):
    raise BridgeError(code, message)

class BridgeError(Exception):
    def __init__(self, code, message):
        self.code, self.message = code, message

def fingerprint(value):
    return hashlib.sha256(json.dumps(value, ensure_ascii=False, sort_keys=True).encode()).hexdigest()

def require_same(expected, current, message):
    if expected != current:
        fail("stale", message)

def require_unique_index(fingerprints, index, message):
    if index >= len(fingerprints) or fingerprints[index] is None:
        fail("permission_denied", message)
    if fingerprints.count(fingerprints[index]) != 1:
        fail("ambiguous", message)

def require_exact_window(app_count, window_count):
    # Distinguish missing accessibility export from title/PID mismatch and
    # ambiguity. None establishes safe focus; every case fails closed.
    if app_count == 0:
        fail("unsupported", "Target application is not exported on the AT-SPI accessibility bus; input requires verified accessible focus")
    if app_count != 1 or window_count > 1:
        fail("ambiguous", "Exact AT-SPI window identity is ambiguous")
    if window_count == 0:
        fail("not_found", "Exact accessible window does not match compositor PID and title")

def interaction_allowed(secret, sensitive_state, visible_state):
    # AT-SPI SENSITIVE denotes user interaction; ENABLED denotes reflection of
    # application state. GTK4 4.22.4 emits SENSITIVE rather than ENABLED:
    # https://github.com/GNOME/gtk/blob/4.22.4/gtk/a11y/gtkatspicontext.c
    return not secret and sensitive_state and visible_state

def run(req):
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi
    Atspi.init()
    # Limit individual D-Bus calls if available; Rust also bounds whole process.
    if hasattr(Atspi, "set_timeout"):
        Atspi.set_timeout(1000, 1500)

    def children(o):
        count = o.get_child_count()
        if not 0 <= count <= 512:
            fail("unsupported", "Accessible child enumeration exceeds bounds")
        for i in range(count):
            c = o.get_child_at_index(i)
            if c is None:
                fail("stale", "Accessible child enumeration incomplete")
            yield c
        if o.get_child_count() != count:
            fail("stale", "Accessible child enumeration changed")

    # Do not inspect names or descendants of unrelated processes.
    desktop = Atspi.get_desktop(0)
    windows = []
    app_count = 0
    if desktop is None:
        fail("unsupported", "AT-SPI desktop is unavailable")
    for app in children(desktop):
        try:
            if app.get_process_id() != req["pid"]:
                continue
            app_count += 1
            for w in children(app):
                if w.get_name() == req["title"] and w.get_process_id() == req["pid"]:
                    if w.get_role_name() in ("frame", "window", "dialog"):
                        windows.append(w)
        except BridgeError:
            raise
        except Exception:
            fail("unsupported", "Accessible target enumeration incomplete")
    require_exact_window(app_count, len(windows))

    def state(o, name):
        return o.get_state_set().contains(getattr(Atspi.StateType, name))

    def sensitive(role, name):
        s = (role + " " + name).lower()
        return any(x in s for x in (
            "password", "passphrase", "secret", "credential", "token",
            "one time code", "verification code", "pin code", "private key",
        ))

    def node_fingerprint(o):
        # Names are hashed, never placed in a selection receipt. Reject secret descendants.
        role = o.get_role_name()
        name = o.get_name() or ""
        try:
            accessible_id = o.get_accessible_id() or ""
        except Exception:
            accessible_id = ""
        if (not interaction_allowed(sensitive(role, name), state(o, "SENSITIVE"), state(o, "VISIBLE"))
                or state(o, "DEFUNCT") or state(o, "STALE")):
            return None
        return fingerprint([o.path, role, accessible_id, name])

    def action_fingerprints(o):
        if not o.is_action():
            return []
        count = o.get_n_actions()
        if not 0 <= count <= 16:
            fail("unsupported", "Accessible action enumeration exceeds bounds")
        names = [o.get_action_name(i) or "" for i in range(count)]
        if o.get_n_actions() != count:
            fail("stale", "Accessible action enumeration changed")
        return [fingerprint(name) if name else None for name in names]

    def selection_fingerprints(o):
        if not o.is_selection():
            return []
        count = o.get_child_count()
        if not 0 <= count <= 256:
            fail("unsupported", "Accessible selection enumeration exceeds bounds")
        return [node_fingerprint(c) for c in children(o)]

    if req["op"] == "focused_guard":
        # Do not read values. An absent/unobservable focused node is not evidence
        # that the focus is safe; deny rather than silently accepting.
        stack = [(windows[0], 0, False)]
        count = 0
        focused = []
        while stack:
            o, depth, ancestor_sensitive = stack.pop()
            count += 1
            if count > 256 or depth > 16:
                fail("unsupported", "Scoped focus discovery exceeds bounds")
            secret = ancestor_sensitive or sensitive(o.get_role_name(), o.get_name() or "")
            if state(o, "DEFUNCT") or state(o, "STALE"):
                fail("stale", "Scoped focus discovery encountered stale node")
            if state(o, "FOCUSED"):
                focused.append(secret)
            for c in children(o):
                if len(stack) >= 256:
                    fail("unsupported", "Scoped focus discovery exceeds bounds")
                stack.append((c, depth + 1, secret))
        if len(focused) != 1:
            fail("unsupported", "Exact accessible focused element unavailable")
        if focused[0]:
            fail("permission_denied", "Focused element is potentially sensitive")
        return dict(state="APPLIED_VERIFIED")

    nodes = []
    objects = {}
    truncated = False
    def walk(o, depth, ancestor_sensitive=False):
        nonlocal truncated
        if len(nodes) >= req["max_nodes"] or depth > req["max_depth"]:
            truncated = True
            return
        role = o.get_role_name()
        name = o.get_name() or ""
        secret = ancestor_sensitive or sensitive(role, name)
        if state(o, "DEFUNCT") or state(o, "STALE"):
            return
        path = o.path or ""
        if not path or path in objects:
            return
        editable = not secret and bool(o.is_editable_text()) and not state(o, "READ_ONLY")
        actions = []
        if not secret and o.is_action():
            actions = [str(o.get_action_name(i) or "")[:100] for i in
                       range(min(o.get_n_actions(), 16))]
        select = not secret and bool(o.is_selection())
        # No get_text() or get_value() during discovery; editable names can be values.
        try:
            accessible_id = o.get_accessible_id() or ""
        except Exception:
            accessible_id = ""
        ident = dict(path=path, role=role, accessible_id=accessible_id,
                     name="" if secret or editable else name[:160],
                     action_fingerprints=[] if secret else action_fingerprints(o),
                     selection_fingerprints=[] if secret else selection_fingerprints(o))
        node = dict(identity=ident, depth=depth,
                    role=role, name=ident["name"], sensitive=secret,
                    editable=editable, actions=actions, selectable=select,
                    enabled=state(o, "SENSITIVE"), visible=state(o, "VISIBLE"),
                    selected=state(o, "SELECTED"))
        nodes.append(node)
        objects[path] = (o, node)
        if not secret:
            for c in children(o):
                if len(nodes) >= req["max_nodes"]:
                    truncated = True
                    break
                walk(c, depth + 1, secret)

    walk(windows[0], 0)
    if req["op"] == "tree":
        return dict(nodes=nodes, bounded=True, truncated=truncated)
    expected = req["identity"]
    obj = objects.get(expected["path"])
    if obj is None:
        fail("stale", "Observed accessible node no longer matches")
    require_same(expected, obj[1]["identity"], "Observed accessible node no longer matches")
    o, n = obj
    if not interaction_allowed(n["sensitive"], n["enabled"], n["visible"]):
        fail("permission_denied", "Node is sensitive, disabled or invisible")
    if req["op"] == "activate":
        if "selection_index" in req and req["selection_index"] is not None:
            i = req["selection_index"]
            if not n["selectable"] or not 0 <= i < min(o.get_child_count(), 256):
                fail("invalid_argument", "Selection unsupported or out of range")
            observed = expected["selection_fingerprints"]
            require_unique_index(observed, i, "Observed selection child is unavailable, sensitive or ambiguous")
            require_same(observed, selection_fingerprints(o), "Selection order or child identity changed")
            c = o.get_child_at_index(i)
            require_same(observed[i], node_fingerprint(c) if c is not None else None,
                         "Selection child changed immediately before dispatch")
            ok = bool(o.select_child(i))
            if not ok:
                fail("uncertain_effect", "Semantic selection was not acknowledged")
            try:
                c = o.get_child_at_index(i)
                confirmed = (bool(o.is_child_selected(i)) and c is not None and
                             node_fingerprint(c) == observed[i])
            except Exception:
                confirmed = False
            return dict(state="APPLIED_VERIFIED" if confirmed else "APPLIED_UNVERIFIED")
        i = req["action_index"]
        if not 0 <= i < len(n["actions"]):
            fail("invalid_argument", "Action index out of range")
        require_unique_index(expected["action_fingerprints"], i, "Observed action is unavailable or ambiguous")
        require_same(expected["action_fingerprints"], action_fingerprints(o),
                     "Action order or identity changed")
        if not o.do_action(i):
            fail("uncertain_effect", "Action was not acknowledged")
        return dict(state="APPLIED_UNVERIFIED")
    if req["op"] == "set":
        if not n["editable"]:
            fail("permission_denied", "Node is not an eligible editable element")
        value = req["value"]
        if not o.set_text_contents(value):
            fail("uncertain_effect", "Text operation was not acknowledged")
        try:
            confirmed = (o.get_character_count() == len(value) and o.get_text(0, len(value)) == value)
        except Exception:
            confirmed = False
        return dict(state="APPLIED_VERIFIED" if confirmed else "APPLIED_UNVERIFIED")
    fail("invalid_argument", "Unknown operation")

if __name__ == "__main__":
    try:
        request = json.loads(sys.stdin.buffer.read(65537))
        result = run(request)
        print(json.dumps({"ok": True, "result": result}, ensure_ascii=False))
    except BridgeError as e:
        print(json.dumps({"ok": False, "code": e.code, "message": e.message}))
    except ImportError:
        print(json.dumps({"ok": False, "code": "unsupported", "message": "PyGObject AT-SPI unavailable"}))
    except Exception:
        # Exception strings may contain application data; never relay them.
        print(json.dumps({"ok": False, "code": "backend_failed", "message": "AT-SPI request failed"}))
