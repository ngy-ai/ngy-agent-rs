//! The \FromPy\ / \ToPy\ impls for the container types: sequences, maps, options
//! and the two nested shapes the bindings pass.
//!
//! They are here rather than in \mod.rs\ because they are a table of
//! interpretations — which Python type maps to which Rust one — and reading that
//! table next to the scalar conversions made both harder to check.

use super::*;

/// A Python argument as a Rust value, without going through JSON.
pub trait FromPy: Sized {
    fn from_py(obj: &Bound<'_, PyAny>) -> Result<Self, String>;
}

/// A Rust result as a Python object, without going through JSON.
pub trait ToPy {
    fn to_py(&self, py: Python<'_>) -> PyResult<Py<PyAny>>;

    /// `to_py` for a value the caller is done with: each part is freed as soon as it is converted.
    fn into_py(self, py: Python<'_>) -> PyResult<Py<PyAny>>
    where
        Self: Sized,
    {
        self.to_py(py)
    }
}

macro_rules! extract {
    ($($t:ty),*) => {$(
        impl FromPy for $t {
            fn from_py(obj: &Bound<'_, PyAny>) -> Result<Self, String> {
                obj.extract::<$t>().map_err(|_| type_error(obj))
            }
        }
        impl ToPy for $t {
            fn to_py(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
                Ok(self.clone().into_pyobject(py)?.to_owned().into_any().unbind())
            }
        }
    )*};
}
extract!(i64, bool);

impl FromPy for String {
    fn from_py(obj: &Bound<'_, PyAny>) -> Result<Self, String> {
        obj.extract::<String>().map_err(|_| {
            if obj.is_instance_of::<PyString>() {
                LONE_SURROGATE.to_string()
            } else {
                type_error(obj)
            }
        })
    }
}

impl ToPy for String {
    fn to_py(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        Ok(PyString::new(py, self).into_any().unbind())
    }
}

impl FromPy for f64 {
    fn from_py(obj: &Bound<'_, PyAny>) -> Result<Self, String> {
        if obj.is_instance_of::<PyFloat>() || obj.is_instance_of::<PyInt>() {
            obj.extract::<f64>().map_err(|_| type_error(obj))
        } else {
            Err(type_error(obj))
        }
    }
}

impl ToPy for f64 {
    fn to_py(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        Ok(PyFloat::new(py, *self).into_any().unbind())
    }
}

impl FromPy for crate::pynum::Num {
    fn from_py(obj: &Bound<'_, PyAny>) -> Result<Self, String> {
        use crate::pynum::Num;
        if obj.is_instance_of::<PyFloat>() {
            return obj
                .extract::<f64>()
                .map(Num::Float)
                .map_err(|_| type_error(obj));
        }
        if obj.is_instance_of::<PyInt>() {
            return obj
                .extract::<i64>()
                .map(Num::Int)
                .map_err(|_| "OverflowError: int too large for the port".to_string());
        }
        Err(type_error(obj))
    }
}

impl ToPy for crate::pynum::Num {
    fn to_py(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        match *self {
            crate::pynum::Num::Int(i) => i.to_py(py),
            crate::pynum::Num::Float(x) => x.to_py(py),
        }
    }
}

impl FromPy for Value {
    fn from_py(obj: &Bound<'_, PyAny>) -> Result<Self, String> {
        from_py(obj)
    }
}

impl ToPy for Value {
    fn to_py(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        to_py(py, self)
    }

    fn into_py(self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        into_py(py, self)
    }
}

impl<T: FromPy> FromPy for Option<T> {
    fn from_py(obj: &Bound<'_, PyAny>) -> Result<Self, String> {
        if obj.is_none() {
            Ok(None)
        } else {
            T::from_py(obj).map(Some)
        }
    }
}

impl<T: ToPy> ToPy for Option<T> {
    fn to_py(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        match self {
            Some(v) => v.to_py(py),
            None => Ok(py.None()),
        }
    }

    fn into_py(self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        match self {
            Some(v) => v.into_py(py),
            None => Ok(py.None()),
        }
    }
}

impl FromPy for Vec<u8> {
    fn from_py(obj: &Bound<'_, PyAny>) -> Result<Self, String> {
        extract_bytes(obj).unwrap_or_else(|| Err(type_error(obj)))
    }
}

impl ToPy for Vec<u8> {
    fn to_py(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        Ok(PyBytes::new(py, self).into_any().unbind())
    }
}

impl FromPy for std::path::PathBuf {
    fn from_py(obj: &Bound<'_, PyAny>) -> Result<Self, String> {
        path_bytes(obj)
            .map(path_from_bytes)
            .ok_or_else(|| type_error(obj))
    }
}

impl ToPy for std::path::PathBuf {
    fn to_py(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        path_to_py(py, self)
    }
}

impl<T: FromPy> FromPy for Vec<T> {
    fn from_py(obj: &Bound<'_, PyAny>) -> Result<Self, String> {
        if !obj.is_instance_of::<PyList>() && !obj.is_instance_of::<PyTuple>() {
            return Err(type_error(obj));
        }
        let mut out = Vec::new();
        for item in obj.try_iter().map_err(|e| e.to_string())? {
            out.push(T::from_py(&item.map_err(|e| e.to_string())?)?);
        }
        Ok(out)
    }
}

impl<T: ToPy> ToPy for Vec<T> {
    fn to_py(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let items: PyResult<Vec<Py<PyAny>>> = self.iter().map(|x| x.to_py(py)).collect();
        Ok(PyList::new(py, items?)?.into_any().unbind())
    }

    fn into_py(self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let items: PyResult<Vec<Py<PyAny>>> = self.into_iter().map(|x| x.into_py(py)).collect();
        Ok(PyList::new(py, items?)?.into_any().unbind())
    }
}

impl<T: FromPy> FromPy for std::collections::HashMap<String, T> {
    fn from_py(obj: &Bound<'_, PyAny>) -> Result<Self, String> {
        let dict = obj.cast::<PyDict>().map_err(|_| type_error(obj))?;
        let mut out = Self::new();
        for (k, v) in dict.iter() {
            out.insert(String::from_py(&k)?, T::from_py(&v)?);
        }
        Ok(out)
    }
}

impl<T: ToPy> ToPy for std::collections::HashMap<String, T> {
    fn to_py(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let dict = PyDict::new(py);
        for (k, v) in self {
            dict.set_item(k, v.to_py(py)?)?;
        }
        Ok(dict.into_any().unbind())
    }

    fn into_py(self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let dict = PyDict::new(py);
        for (k, v) in self {
            dict.set_item(k, v.into_py(py)?)?;
        }
        Ok(dict.into_any().unbind())
    }
}

macro_rules! tuples {
    ($(($($t:ident $i:tt),+)),*) => {$(
        impl<$($t: FromPy),+> FromPy for ($($t,)+) {
            fn from_py(obj: &Bound<'_, PyAny>) -> Result<Self, String> {
                let t = obj.cast::<PyTuple>().map_err(|_| type_error(obj))?;
                Ok(($($t::from_py(&t.get_item($i).map_err(|e| e.to_string())?)?,)+))
            }
        }
        impl<$($t: ToPy),+> ToPy for ($($t,)+) {
            fn to_py(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
                Ok(PyTuple::new(py, [$(self.$i.to_py(py)?),+])?.into_any().unbind())
            }
        }
    )*};
}
tuples!((A 0, B 1), (A 0, B 1, C 2), (A 0, B 1, C 2, D 3));
