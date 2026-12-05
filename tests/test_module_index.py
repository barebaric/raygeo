"""The ``__all__`` index of the native modules.

PyO3 keeps a module's ``__all__`` itself: every class, function and
sub-module added to the module is appended to it. A module that also sets
``__all__`` by hand, through the same ``add``, lists each of its names
twice.
"""

import types

import raygeo.raygeo
from raygeo.formats.dxf import writer


def native_modules():
    """Yield ``(path, module)`` for every native module, depth-first."""
    root = raygeo.raygeo
    pending = [("raygeo", root)]
    seen = {id(root)}
    while pending:
        path, module = pending.pop()
        yield path, module
        for name, value in sorted(vars(module).items()):
            if name.startswith("__") or id(value) in seen:
                continue
            if not isinstance(value, types.ModuleType):
                continue
            if hasattr(value, "__file__"):
                continue
            seen.add(id(value))
            pending.append((f"{path}.{name}", value))


def faults_of(module):
    """What is wrong with a module's ``__all__``, or an empty list."""
    names = list(getattr(module, "__all__", []))
    faults = [
        f"lists {name!r} {names.count(name)} times"
        for name in sorted(set(names))
        if names.count(name) > 1
    ]
    return faults + [
        f"lists {name!r}, which is not an attribute of the module"
        for name in names
        if not hasattr(module, name)
    ]


def test_every_native_module_lists_each_name_once():
    faults = {
        path: faults
        for path, module in native_modules()
        if (faults := faults_of(module))
    }

    assert faults == {}


def test_dxf_writer_lists_its_function_once():
    assert writer.__all__ == ["write"]
