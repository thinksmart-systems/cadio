//! Writing a body as an STL file.
//!
//! STL is the smallest honest way out of the application: it needs nothing but triangles,
//! so what it exports is bounded by what the tessellator can state. A body that cannot be
//! meshed is refused by name rather than written as something that looks like it.
//!
//! The format has no units. The header therefore says which unit the numbers are in, in a
//! line a person can read, because a 20 mm part and a 20 inch part are the same file
//! otherwise.

use std::path::Path;

use cadio_kernel::{Triangle, tessellate};
use cadio_model::{Body, Tolerance};

/// What a binary file's header begins with, so the unit it carries can be found again.
const BINARY_UNIT: &str = "Cadio binary STL unit: ";

/// Why a body could not be written, or a file could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StlError {
    /// The tessellator refused the geometry, with its own words.
    NotMeshed(String),
    /// The text is not the ASCII STL it claims to be, at this line.
    Malformed { line: usize, what: String },
    /// The bytes are not the binary file its header declares.
    Bytes(String),
    /// The file could not be read or written.
    Io(String),
}

impl std::fmt::Display for StlError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StlError::Malformed { line, what } => write!(formatter, "line {line}: {what}"),
            other => formatter.write_str(other.words()),
        }
    }
}

impl std::error::Error for StlError {}

impl StlError {
    pub fn words(&self) -> &str {
        match self {
            StlError::NotMeshed(reason) => reason,
            StlError::Malformed { what, .. } => what,
            StlError::Bytes(what) => what,
            StlError::Io(what) => what,
        }
    }
}

/// Read ASCII STL back into triangles.
///
/// A file that cannot be read back is not evidence that a file was written well, so this
/// exists for the tests and for an agent that wants to check what it exported.
pub fn read_ascii(text: &str) -> Result<Vec<Triangle>, StlError> {
    let mut triangles = Vec::new();
    let mut corners: Vec<cadio_model::Point3> = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.starts_with("//") {
            continue;
        }
        if let Some(rest) = line.strip_prefix("vertex ") {
            let mut parts = rest.split_whitespace();
            let mut number = || -> Result<f64, StlError> {
                parts
                    .next()
                    .ok_or_else(|| StlError::Malformed {
                        line: index + 1,
                        what: "a vertex has three coordinates".to_owned(),
                    })?
                    .parse()
                    .map_err(|_| StlError::Malformed {
                        line: index + 1,
                        what: format!("`{line}` is not three numbers"),
                    })
            };
            let point = cadio_model::Point3::new(number()?, number()?, number()?);
            corners.push(point);
            if corners.len() == 3 {
                triangles.push(Triangle {
                    a: corners[0],
                    b: corners[1],
                    c: corners[2],
                });
                corners.clear();
            }
        } else if line.starts_with("endsolid") && !corners.is_empty() {
            return Err(StlError::Malformed {
                line: index + 1,
                what: "the last facet has fewer than three vertices".to_owned(),
            });
        }
    }
    Ok(triangles)
}

/// Write a body as ASCII STL, naming the unit in the header.
pub fn write_ascii(body: &Body, unit: &str, tolerance: Tolerance) -> Result<String, StlError> {
    let triangles =
        tessellate(body, tolerance).map_err(|error| StlError::NotMeshed(error.to_string()))?;
    Ok(write_triangles(&triangles, unit))
}

/// Write triangles that are already meshed.
pub fn write_triangles(triangles: &[Triangle], unit: &str) -> String {
    let mut text = String::with_capacity(triangles.len() * 240);
    // The unit in the header, twice: in the solid's name, which is where a parser looks,
    // and in a comment a person reads. `//` is not STL grammar, so a reader must skip the
    // line — ours does — and the name is the copy that survives a strict parser.
    text.push_str(&format!(
        "solid cadio {unit}\n// unit: {unit} — every coordinate below is in {unit}\n"
    ));
    for triangle in triangles {
        let normal = normal_of(*triangle);
        text.push_str(&format!(
            " facet normal {:e} {:e} {:e}\n  outer loop\n",
            normal.0, normal.1, normal.2
        ));
        for point in [triangle.a, triangle.b, triangle.c] {
            text.push_str(&format!(
                "   vertex {:e} {:e} {:e}\n",
                point.x, point.y, point.z
            ));
        }
        text.push_str("  endloop\n endfacet\n");
    }
    text.push_str(&format!("endsolid cadio {unit}\n"));
    text
}

/// Write triangles as binary STL, recording the unit in the 80-byte header.
///
/// Coordinates are stored as `f32`, which is what the format is: a binary file is a display
/// mesh, and the volume it encloses is only as exact as single precision allows.
pub fn write_binary(path: &Path, triangles: &[Triangle], unit: &str) -> Result<(), StlError> {
    let bytes = binary_bytes(triangles, unit)?;
    std::fs::write(path, bytes)
        .map_err(|error| StlError::Io(format!("{}: {error}", path.display())))
}

/// Read binary STL back into triangles, and the unit its header recorded.
///
/// The declared count must account for every byte in the file: a file with triangles missing
/// or appended to is refused rather than read as the smaller shape it looks like.
pub fn read_binary(path: &Path) -> Result<(Vec<Triangle>, String), StlError> {
    let bytes = std::fs::read(path)
        .map_err(|error| StlError::Io(format!("{}: {error}", path.display())))?;
    if bytes.len() < 84 {
        return Err(StlError::Bytes(format!(
            "{} bytes is less than the 84 a binary STL header needs",
            bytes.len()
        )));
    }
    let header = String::from_utf8_lossy(&bytes[..80]).trim_end().to_owned();
    let unit = header.strip_prefix(BINARY_UNIT).ok_or_else(|| {
        StlError::Bytes(format!(
            "the header does not begin with `{BINARY_UNIT}`, so the file does not say which \
             unit it is in"
        ))
    })?;
    let count = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
    let expected = 84 + 50 * count;
    if bytes.len() != expected {
        return Err(StlError::Bytes(format!(
            "the header declares {count} triangles, which needs {expected} bytes, but the file is \
             {} bytes",
            bytes.len()
        )));
    }
    let unit = unit.to_owned();
    let mut triangles = Vec::with_capacity(count);
    let mut at = 84;
    for _ in 0..count {
        // The stored normal is skipped: it is the writer's own, and a reader that trusted it
        // over the vertices would believe a file whose facets disagree with their normals.
        at += 12;
        let mut corner = || {
            let x = f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
            let y =
                f32::from_le_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]]);
            let z =
                f32::from_le_bytes([bytes[at + 8], bytes[at + 9], bytes[at + 10], bytes[at + 11]]);
            at += 12;
            cadio_model::Point3::new(f64::from(x), f64::from(y), f64::from(z))
        };
        triangles.push(Triangle {
            a: corner(),
            b: corner(),
            c: corner(),
        });
        at += 2;
    }
    Ok((triangles, unit))
}

fn binary_bytes(triangles: &[Triangle], unit: &str) -> Result<Vec<u8>, StlError> {
    let mut header = [b' '; 80];
    let label = format!("{BINARY_UNIT}{unit}");
    if label.len() > header.len() {
        return Err(StlError::Bytes(format!(
            "the unit name `{unit}` does not fit the 80-byte header"
        )));
    }
    header[..label.len()].copy_from_slice(label.as_bytes());
    let count = u32::try_from(triangles.len()).map_err(|_| {
        StlError::Bytes("a binary STL holds at most 4294967295 triangles".to_owned())
    })?;
    let mut bytes = Vec::with_capacity(84 + 50 * triangles.len());
    bytes.extend_from_slice(&header);
    bytes.extend_from_slice(&count.to_le_bytes());
    for triangle in triangles {
        let normal = normal_of(*triangle);
        for value in [normal.0, normal.1, normal.2] {
            bytes.extend_from_slice(&(value as f32).to_le_bytes());
        }
        for point in [triangle.a, triangle.b, triangle.c] {
            for value in [point.x, point.y, point.z] {
                bytes.extend_from_slice(&(value as f32).to_le_bytes());
            }
        }
        bytes.extend_from_slice(&0u16.to_le_bytes());
    }
    Ok(bytes)
}

fn normal_of(triangle: Triangle) -> (f64, f64, f64) {
    let ab = (
        triangle.b.x - triangle.a.x,
        triangle.b.y - triangle.a.y,
        triangle.b.z - triangle.a.z,
    );
    let ac = (
        triangle.c.x - triangle.a.x,
        triangle.c.y - triangle.a.y,
        triangle.c.z - triangle.a.z,
    );
    let cross = (
        ab.1 * ac.2 - ab.2 * ac.1,
        ab.2 * ac.0 - ab.0 * ac.2,
        ab.0 * ac.1 - ab.1 * ac.0,
    );
    let length = (cross.0 * cross.0 + cross.1 * cross.1 + cross.2 * cross.2).sqrt();
    if length == 0.0 {
        (0.0, 0.0, 0.0)
    } else {
        (cross.0 / length, cross.1 / length, cross.2 / length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_triangle_is_written_with_its_normal_and_its_vertices() {
        let triangle = Triangle {
            a: cadio_model::Point3::new(0.0, 0.0, 0.0),
            b: cadio_model::Point3::new(1.0, 0.0, 0.0),
            c: cadio_model::Point3::new(0.0, 1.0, 0.0),
        };
        let text = write_triangles(&[triangle], "mm");
        assert!(text.starts_with("solid cadio mm"), "{text}");
        assert!(
            text.contains("// unit: mm"),
            "the header says the unit: {text}"
        );
        assert!(text.contains("facet normal 0e0 0e0 1e0"), "{text}");
        assert_eq!(text.matches("vertex").count(), 3, "{text}");
        assert!(text.trim_end().ends_with("endsolid cadio mm"), "{text}");
    }
}
