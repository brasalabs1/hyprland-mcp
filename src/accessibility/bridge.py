"""Scoped AT-SPI compatibility bridge. Input/output only over stdio JSON."""
import json
import sys

def fail(code, message):
    raise BridgeError(code, message)

class BridgeError(Exception):
    def __init__(self, code, message):
        self.code, self.message = code, message

def run(req):
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi
    Atspi.init()
    # Limit individual D-Bus calls if available; Rust also bounds whole process.
    if hasattr(Atspi, "set_timeout"):
        Atspi.set_timeout(1000, 1500)

    def children(o):
        count = min(o.get_child_count(), 512)
        for i in range(count):
            c = o.get_child_at_index(i)
            if c is not None:
                yield c

    # Do not inspect names or descendants of unrelated processes.
    desktop = Atspi.get_desktop(0)
    windows = []
    if desktop is None:
        fail("unsupported", "AT-SPI desktop is unavailable")
    for app in children(desktop):
        try:
            if app.get_process_id() != req["pid"]:
                continue
            for w in children(app):
                if w.get_name() == req["title"] and w.get_process_id() == req["pid"]:
                    if w.get_role_name() in ("frame", "window", "dialog"):
                        windows.append(w)
        except Exception:
            continue
    if len(windows) != 1:
        fail("ambiguous" if len(windows) > 1 else "not_found",
             "Exact AT-SPI window identity not unique")

    def state(o, name):
        return o.get_state_set().contains(getattr(Atspi.StateType, name))

    def sensitive(role, name):
        s = (role + " " + name).lower()
        return any(x in s for x in (
            "password", "passphrase", "secret", "credential", "token",
            "one time code", "verification code", "pin code", "private key",
        ))

    nodes = []
    objects = {}
    def walk(o, depth, ancestor_sensitive=False):
        if len(nodes) >= req["max_nodes"] or depth > req["max_depth"]:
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
        ident = dict(path=path, role=role, accessible_id=o.get_accessible_id() or "",
                     name="" if secret or editable else name[:160])
        node = dict(identity=ident, depth=depth,
                    role=role, name=ident["name"], sensitive=secret,
                    editable=editable, actions=actions, selectable=select,
                    enabled=state(o, "ENABLED"), visible=state(o, "VISIBLE"),
                    selected=state(o, "SELECTED"))
        nodes.append(node)
        objects[path] = (o, node)
        if not secret:
            for c in children(o):
                if len(nodes) >= req["max_nodes"]:
                    break
                walk(c, depth + 1, secret)

    walk(windows[0], 0)
    if req["op"] == "tree":
        return dict(nodes=nodes, bounded=True)
    expected = req["identity"]
    obj = objects.get(expected["path"])
    if obj is None or obj[1]["identity"] != expected:
        fail("stale", "Observed accessible node no longer matches")
    o, n = obj
    if n["sensitive"] or not n["enabled"] or not n["visible"]:
        fail("permission_denied", "Node is sensitive, disabled or invisible")
    if req["op"] == "activate":
        if "selection_index" in req and req["selection_index"] is not None:
            i = req["selection_index"]
            if not n["selectable"] or not 0 <= i < min(o.get_child_count(), 256):
                fail("invalid_argument", "Selection unsupported or out of range")
            ok = bool(o.select_child(i))
            if not ok:
                fail("uncertain_effect", "Semantic selection was not acknowledged")
            try:
                confirmed = bool(o.is_child_selected(i))
            except Exception:
                confirmed = False
            return dict(state="APPLIED_VERIFIED" if confirmed else "APPLIED_UNVERIFIED")
        i = req["action_index"]
        if not 0 <= i < len(n["actions"]):
            fail("invalid_argument", "Action index out of range")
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
            confirmed = o.get_text(0, -1) == value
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
