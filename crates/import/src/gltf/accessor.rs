use std::borrow::Cow;

use super::{get, schema};
use crate::{ImportError as Error, MAX_INDICES, Result, spend};

const I8: u32 = 5120;
const U8: u32 = 5121;
const I16: u32 = 5122;
const U16: u32 = 5123;
const U32: u32 = 5125;
const F32: u32 = 5126;

/// Allowed encodings depend on what an accessor represents.
pub(super) enum Encoding {
    Float,
    FloatOrUnorm,
    Rotation,
}

#[derive(Clone, Copy)]
pub(super) struct View<'a> {
    pub bytes: &'a [u8],
    offset: usize,
    stride: Option<usize>,
}

impl<'a> View<'a> {
    pub fn new(view: &schema::View, buffers: &'a [Cow<'_, [u8]>]) -> Result<Self> {
        let buffer = get(buffers, view.buffer, "buffer index")?;
        let bytes = buffer
            .get(view.byte_offset..)
            .and_then(|b| b.get(..view.byte_length))
            .ok_or(Error::Bounds("bufferView"))?;
        if bytes.is_empty()
            || view
                .byte_stride
                .is_some_and(|s| !(4..=252).contains(&s) || s % 4 != 0)
        {
            return Err(Error::Invalid("bufferView size or stride"));
        }
        Ok(Self {
            bytes,
            offset: view.byte_offset,
            stride: view.byte_stride,
        })
    }

    // Prove the entire range before the iterator touches a single component.
    fn rows(self, start: usize, count: usize, layout: Layout, packed: bool) -> Result<Rows<'a>> {
        let stride = self.stride.unwrap_or(layout.size);
        if stride < layout.size
            || (packed && self.stride.is_some())
            || !start.is_multiple_of(layout.alignment)
            || !self.offset.is_multiple_of(layout.alignment)
        {
            return Err(Error::Invalid("accessor stride or alignment"));
        }
        let bytes = self
            .bytes
            .get(start..)
            .ok_or(Error::Bounds("accessor offset"))?;
        let end = (count - 1)
            .checked_mul(stride)
            .and_then(|n| n.checked_add(layout.size))
            .ok_or(Error::Bounds("accessor size"))?;
        if end > bytes.len() {
            return Err(Error::Bounds("accessor range"));
        }
        Ok(Rows {
            bytes,
            stride,
            size: layout.size,
        })
    }
}

#[derive(Clone, Copy)]
struct Layout {
    size: usize,
    alignment: usize,
}

#[derive(Clone, Copy)]
struct Rows<'a> {
    bytes: &'a [u8],
    stride: usize,
    size: usize,
}

impl<'a> Rows<'a> {
    fn row(self, index: usize) -> &'a [u8] {
        let start = index * self.stride;
        &self.bytes[start..start + self.size]
    }
}

#[derive(Clone, Copy)]
struct Sparse<'a> {
    indices: Rows<'a>,
    values: Rows<'a>,
    count: usize,
}

#[derive(Clone, Copy)]
struct Accessor<'a> {
    base: Rows<'a>,
    sparse: Option<Sparse<'a>>,
    count: usize,
    component: u32,
    normalized: bool,
    shape: &'a str,
}

fn uint(bytes: &[u8]) -> u32 {
    match bytes {
        [a] => (*a).into(),
        [a, b] => u16::from_le_bytes([*a, *b]).into(),
        [a, b, c, d] => u32::from_le_bytes([*a, *b, *c, *d]),
        _ => unreachable!("invalid unsigned integer layout"),
    }
}

fn unsigned_size(component: u32) -> Result<usize> {
    match component {
        U8 => Ok(1),
        U16 => Ok(2),
        U32 => Ok(4),
        _ => Err(Error::Invalid("unsigned component type")),
    }
}

impl<'a> Accessor<'a> {
    fn new(a: &'a schema::Accessor, views: &[View<'a>], sparse_budget: &mut usize) -> Result<Self> {
        if a.count == 0 || a.count > MAX_INDICES {
            return Err(Error::Invalid("accessor count"));
        }
        let width: usize = match a.component_type {
            I8 | U8 => 1,
            I16 | U16 => 2,
            F32 | U32 => 4,
            _ => return Err(Error::Invalid("accessor componentType")),
        };
        if a.normalized && width == 4 {
            return Err(Error::Invalid("normalized 32-bit accessor"));
        }
        let size = match a.shape.as_str() {
            "SCALAR" => width,
            "VEC2" => width * 2,
            "VEC3" => width * 3,
            "VEC4" => width * 4,
            "MAT2" => (width * 2).next_multiple_of(4) * 2,
            "MAT3" => (width * 3).next_multiple_of(4) * 3,
            "MAT4" => width * 16,
            _ => return Err(Error::Invalid("accessor type")),
        };
        let layout = Layout {
            size,
            alignment: width,
        };
        let base = match a.buffer_view {
            Some(id) => get(views, id, "accessor bufferView")?.rows(
                a.byte_offset,
                a.count,
                layout,
                false,
            )?,
            None if a.byte_offset == 0 => Rows {
                bytes: &[0; 64],
                size,
                stride: 0,
            },
            None => return Err(Error::Invalid("byteOffset without bufferView")),
        };
        let sparse = if let Some(s) = &a.sparse {
            if s.count == 0 || s.count > a.count {
                return Err(Error::Invalid("sparse count"));
            }
            spend(sparse_budget, s.count, "sparse entries")?;
            let width = unsigned_size(s.indices.component_type)?;
            let indices = get(views, s.indices.buffer_view, "sparse index view")?.rows(
                s.indices.byte_offset,
                s.count,
                Layout {
                    size: width,
                    alignment: width,
                },
                true,
            )?;
            let values = get(views, s.values.buffer_view, "sparse values view")?.rows(
                s.values.byte_offset,
                s.count,
                layout,
                true,
            )?;
            let mut prev = None;
            for k in 0..s.count {
                let index = uint(indices.row(k)) as usize;
                if index >= a.count || prev.is_some_and(|p| p >= index) {
                    return Err(Error::Invalid("sparse index order or range"));
                }
                prev = Some(index);
            }
            Some(Sparse {
                indices,
                values,
                count: s.count,
            })
        } else {
            None
        };
        Ok(Self {
            base,
            sparse,
            count: a.count,
            component: a.component_type,
            normalized: a.normalized,
            shape: &a.shape,
        })
    }

    /// Merge sorted sparse overrides in a single pass, including implicit zero bases.
    fn rows(self) -> impl ExactSizeIterator<Item = &'a [u8]> {
        let mut k = 0;
        let mut next = self.sparse.map(|s| uint(s.indices.row(0)) as usize);
        (0..self.count).map(move |i| {
            if let Some(sparse) = self.sparse
                && next == Some(i)
            {
                let row = sparse.values.row(k);
                k += 1;
                next = (k < sparse.count).then(|| uint(sparse.indices.row(k)) as usize);
                return row;
            }
            self.base.row(i)
        })
    }
}

pub(super) struct Data<'a>(Vec<Accessor<'a>>);

impl<'a> Data<'a> {
    pub fn new(accessors: &'a [schema::Accessor], views: &[View<'a>]) -> Result<Self> {
        let mut budget = MAX_INDICES;
        let data = accessors
            .iter()
            .map(|a| Accessor::new(a, views, &mut budget))
            .collect::<Result<_>>()?;
        Ok(Self(data))
    }

    fn get(&self, id: usize) -> Result<Accessor<'a>> {
        get(&self.0, id, "accessor index").copied()
    }

    pub fn is_rgb(&self, id: usize) -> Result<bool> {
        Ok(self.get(id)?.shape == "VEC3")
    }

    pub fn floats<const N: usize>(
        &self,
        id: usize,
        encoding: Encoding,
    ) -> Result<impl ExactSizeIterator<Item = Result<[f32; N]>> + 'a> {
        let a = self.get(id)?;
        let allowed = a.component == F32
            || (a.normalized
                && match encoding {
                    Encoding::Float => false,
                    Encoding::FloatOrUnorm => matches!(a.component, U8 | U16),
                    Encoding::Rotation => matches!(a.component, I8 | U8 | I16 | U16),
                });
        if !matches!(
            (N, a.shape),
            (1, "SCALAR") | (2, "VEC2") | (3, "VEC3") | (4, "VEC4") | (16, "MAT4")
        ) || !allowed
        {
            return Err(Error::Invalid("floating-point accessor type"));
        }
        let component = a.component;
        Ok(a.rows().map(move |row| {
            let mut out = [0.; N];
            for (v, bytes) in out.iter_mut().zip(row.chunks_exact(row.len() / N)) {
                *v = match bytes {
                    [a] if component == I8 => (f32::from(*a as i8) / 127.).max(-1.),
                    [a] => f32::from(*a) / 255.,
                    [a, b] if component == I16 => {
                        (f32::from(i16::from_le_bytes([*a, *b])) / 32767.).max(-1.)
                    }
                    [a, b] => f32::from(u16::from_le_bytes([*a, *b])) / 65535.,
                    [a, b, c, d] => f32::from_le_bytes([*a, *b, *c, *d]),
                    _ => unreachable!("invalid float layout"),
                };
                if !v.is_finite() {
                    return Err(Error::Invalid("non-finite accessor value"));
                }
            }
            Ok(out)
        }))
    }

    pub fn indices(&self, id: usize) -> Result<impl ExactSizeIterator<Item = u32> + 'a> {
        let a = self.get(id)?;
        if a.shape != "SCALAR" || a.normalized || a.base.stride > a.base.size {
            return Err(Error::Invalid("index accessor"));
        }
        unsigned_size(a.component)?;
        Ok(a.rows().map(uint))
    }

    pub fn joints(&self, id: usize) -> Result<impl ExactSizeIterator<Item = [u16; 4]> + 'a> {
        let a = self.get(id)?;
        if a.shape != "VEC4" || a.normalized || !matches!(a.component, U8 | U16) {
            return Err(Error::Invalid("joint accessor"));
        }
        Ok(a.rows().map(|bytes| {
            let size = bytes.len() / 4;
            std::array::from_fn(|i| uint(&bytes[i * size..(i + 1) * size]) as u16)
        }))
    }
}
