use pyo3::prelude::*;
use pyo3_stub_gen::derive::{
    gen_stub_pyclass, gen_stub_pyfunction, gen_stub_pymethods,
};

use crate::ops::assembly::contour::{
    assemble_contour, ContourSelection as CoreContourSelection,
    ContourSpec as CoreContourSpec,
};
use crate::python::ops::assembly::result::PyAssemblyResult;
use crate::python::ops::part::part::PyPart;

pub(crate) fn register(assembly_mod: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = assembly_mod.py();
    let m = PyModule::new(py, "contour")?;
    m.add_function(pyo3::wrap_pyfunction!(contour_py, m.clone())?)?;
    m.add_class::<PyContourSelection>()?;
    m.add_class::<PyContourSpec>()?;
    assembly_mod.add_submodule(&m)?;

    let sys_modules = py.import("sys")?.getattr("modules")?;
    sys_modules.set_item("raygeo.ops.assembly.contour", &m)?;

    Ok(())
}

/// Selects which source contour classes the contour assembler emits.
///
/// The values combine with bitwise operators, for example
/// ``ContourSelection.OUTERMOST | ContourSelection.NESTED``.
/// ``ALL`` selects every class and is the default.
#[gen_stub_pyclass]
#[pyclass(
    module = "raygeo.ops.assembly.contour",
    name = "ContourSelection",
    frozen,
    eq,
    hash,
    from_py_object
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PyContourSelection(pub CoreContourSelection);

impl From<PyContourSelection> for CoreContourSelection {
    fn from(selection: PyContourSelection) -> Self {
        selection.0
    }
}

#[gen_stub_pymethods]
#[pyo3::pymethods]
impl PyContourSelection {
    #[classattr]
    pub const OUTERMOST: PyContourSelection =
        PyContourSelection(CoreContourSelection::OUTERMOST);
    #[classattr]
    pub const NESTED: PyContourSelection =
        PyContourSelection(CoreContourSelection::NESTED);
    #[classattr]
    pub const OPEN: PyContourSelection =
        PyContourSelection(CoreContourSelection::OPEN);
    #[classattr]
    pub const ALL: PyContourSelection =
        PyContourSelection(CoreContourSelection::ALL);

    /// Combine two selections with bitwise OR.
    fn __or__(&self, other: &Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Intersect two selections with bitwise AND.
    fn __and__(&self, other: &Self) -> Self {
        Self(self.0 & other.0)
    }

    /// Compute the symmetric difference of two selections.
    fn __xor__(&self, other: &Self) -> Self {
        Self(self.0 ^ other.0)
    }

    /// Invert the selection within the known contour classes.
    fn __invert__(&self) -> Self {
        Self(CoreContourSelection::ALL.difference(self.0))
    }

    /// Check whether this selection contains every class in *other*.
    fn __contains__(&self, other: &Self) -> bool {
        self.0.contains(other.0)
    }

    /// Check whether at least one contour class is selected.
    fn __bool__(&self) -> bool {
        !self.0.is_empty()
    }

    /// Return a string representation like
    /// ``ContourSelection.OUTERMOST|NESTED``.
    fn __repr__(&self) -> String {
        let mut names = Vec::new();
        if self.0.contains(CoreContourSelection::OUTERMOST) {
            names.push("OUTERMOST");
        }
        if self.0.contains(CoreContourSelection::NESTED) {
            names.push("NESTED");
        }
        if self.0.contains(CoreContourSelection::OPEN) {
            names.push("OPEN");
        }
        if self.0 == CoreContourSelection::ALL {
            "ContourSelection.ALL".to_string()
        } else if names.is_empty() {
            "ContourSelection()".to_string()
        } else {
            format!("ContourSelection.{}", names.join("|"))
        }
    }

    fn __str__(&self) -> String {
        self.__repr__()
    }

    /// The raw bit value of the selection.
    #[getter]
    fn value(&self) -> u8 {
        self.0.bits()
    }
}

/// Parameters for the ``contour`` assembler.
///
/// Construct with ``ContourSpec(offset_mm, cut_side,
/// overcut, cut_order, remove_inner, arc_tolerance, allow_arcs,
/// supports_curves, operates_on)``. Wrap in an
/// :class:`~raygeo.ops.assembly.Assembler` instance to drive the
/// `Assembler` trait.
#[gen_stub_pyclass]
#[pyclass(
    module = "raygeo.ops.assembly.contour",
    name = "ContourSpec",
    frozen,
    eq,
    from_py_object
)]
#[derive(Clone, PartialEq)]
pub struct PyContourSpec {
    /// Total path offset distance in mm.
    #[pyo3(get)]
    pub offset_mm: f64,
    /// ``"centerline"``, ``"outside"``, or ``"inside"``.
    #[pyo3(get)]
    pub cut_side: String,
    /// Distance to extend closed contours past their start point (mm).
    #[pyo3(get)]
    pub overcut: f64,
    /// ``"inside_outside"`` or ``"outside_inside"``.
    #[pyo3(get)]
    pub cut_order: String,
    /// Deprecated: prefer ``operates_on``. Remove inner (hole) contours.
    #[pyo3(get)]
    pub remove_inner: bool,
    /// Curve fitting tolerance in mm; when > 0 arcs/beziers are fitted.
    #[pyo3(get)]
    pub arc_tolerance: f64,
    /// Fit arcs when arc_tolerance > 0.
    #[pyo3(get)]
    pub allow_arcs: bool,
    /// Keep Bézier curves when arc_tolerance > 0.
    #[pyo3(get)]
    pub supports_curves: bool,
    /// Selected contour classes.
    #[pyo3(get)]
    pub operates_on: PyContourSelection,
}

impl PyContourSpec {
    /// Convert into the core-layer spec.
    pub fn into_core(self) -> CoreContourSpec {
        CoreContourSpec {
            offset_mm: self.offset_mm,
            cut_side: self.cut_side,
            overcut: self.overcut,
            cut_order: self.cut_order,
            remove_inner: self.remove_inner,
            operates_on: self.operates_on.into(),
            arc_tolerance: self.arc_tolerance,
            allow_arcs: self.allow_arcs,
            supports_curves: self.supports_curves,
        }
    }
}

#[gen_stub_pymethods]
#[pyo3::pymethods]
impl PyContourSpec {
    #[new]
    #[pyo3(signature = (
        offset_mm = 0.0,
        cut_side = "centerline",
        overcut = 0.0,
        cut_order = "inside_outside",
        remove_inner = false,
        arc_tolerance = 0.0,
        allow_arcs = true,
        supports_curves = false,
        operates_on = PyContourSelection(CoreContourSelection::ALL),
    ))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        offset_mm: f64,
        cut_side: &str,
        overcut: f64,
        cut_order: &str,
        remove_inner: bool,
        arc_tolerance: f64,
        allow_arcs: bool,
        supports_curves: bool,
        operates_on: PyContourSelection,
    ) -> Self {
        PyContourSpec {
            offset_mm,
            cut_side: cut_side.to_string(),
            overcut,
            cut_order: cut_order.to_string(),
            remove_inner,
            arc_tolerance,
            allow_arcs,
            supports_curves,
            operates_on,
        }
    }
}

#[gen_stub_pyfunction(
    python = r#"
    import raygeo
    from raygeo.ops.assembly.contour import ContourSelection

    def contour(
        part: raygeo.ops.part.Part,
        offset_mm: float = 0.0,
        cut_side: str = "centerline",
        overcut: float = 0.0,
        cut_order: str = "inside_outside",
        remove_inner: bool = False,
        arc_tolerance: float = 0.0,
        allow_arcs: bool = True,
        supports_curves: bool = False,
        operates_on: ContourSelection = ContourSelection.ALL,
    ) -> raygeo.ops.assembly.AssemblyResult:
        """Trace contours from the part geometry.

        Extracts the vector geometry from *part*, computes the total
        offset from offset / cut-side, applies it with
        winding-order normalisation and offset fallback, selects the
        requested contour classes, orders inner/outer contours,
        applies overcut, optionally fits arcs and curves, and returns
        the result as an :class:`AssemblyResult`.

        :param part: The part whose geometry defines the contours.
        :param offset_mm: Total path offset distance in mm
            (default 0.0).
        :param cut_side: ``"centerline"``, ``"outside"``, or
            ``"inside"`` (default ``"centerline"``).
        :param overcut: Distance to extend closed contours past their
            start point (mm, default 0.0).
        :param cut_order: ``"inside_outside"`` or ``"outside_inside"``
            (default ``"inside_outside"``).
        :param remove_inner: Deprecated; use *operates_on*. Remove
            inner (hole) contours (default False).
        :param arc_tolerance: Curve fitting tolerance in mm; when > 0
            arcs/beziers are fitted (default 0.0).
        :param allow_arcs: Fit arcs when arc_tolerance > 0 (default True).
        :param supports_curves: Keep Bézier curves when arc_tolerance > 0
            (default False).
        :param operates_on: Selected contour classes (default
            ``ContourSelection.ALL``).
        :returns: An :class:`AssemblyResult` with the contour path.
        :raises ValueError: If the part has no geometry.
        """
    "#,
    module = "raygeo.ops.assembly.contour"
)]
#[allow(clippy::too_many_arguments)]
#[pyfunction(name = "contour")]
#[pyo3(signature = (
    part,
    offset_mm = 0.0,
    cut_side = "centerline",
    overcut = 0.0,
    cut_order = "inside_outside",
    remove_inner = false,
    arc_tolerance = 0.0,
    allow_arcs = true,
    supports_curves = false,
    operates_on = PyContourSelection(CoreContourSelection::ALL),
))]
fn contour_py(
    part: &PyPart,
    offset_mm: f64,
    cut_side: &str,
    overcut: f64,
    cut_order: &str,
    remove_inner: bool,
    arc_tolerance: f64,
    allow_arcs: bool,
    supports_curves: bool,
    operates_on: PyContourSelection,
) -> PyResult<PyAssemblyResult> {
    let face = part.inner.face("").ok_or_else(|| {
        pyo3::exceptions::PyValueError::new_err("no default face")
    })?;
    let (ops, meta, _cut_polygons) = assemble_contour(
        face,
        offset_mm,
        cut_side,
        overcut,
        cut_order,
        remove_inner,
        operates_on.into(),
        arc_tolerance,
        allow_arcs,
        supports_curves,
    )?;
    Ok(PyAssemblyResult::from_parts(ops, meta, None, vec![]))
}
