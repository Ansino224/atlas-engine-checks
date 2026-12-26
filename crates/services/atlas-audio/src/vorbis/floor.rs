//! Floor type 1 (specification section 7): a piecewise-linear spectral envelope on a dB scale.
//! Packet decode reads the Y values of the X list; curve synthesis unwraps them against their
//! neighbours' prediction and draws the integer lines, then looks each point up in the inverse dB
//! table. Floor type 0 (LSP) is refused at setup: no encoder in use writes it (L-audio-03).

use super::bits::BitReader;
use super::codebook::{ilog, Codebook, Refusal};

/// The most points of a floor's X list, the two implicit ones included.
const MAX_POINTS: usize = 65; // fixed: the specification
/// The range of the Y values for each multiplier.
const RANGES: [i32; 4] = [256, 128, 86, 64]; // fixed: the specification

/// `floor1_inverse_dB_table` (section 10.1): 256 steps of about 0.55 dB from -140 dB to 0.
#[rustfmt::skip]
#[expect(
    clippy::unreadable_literal,
    clippy::excessive_precision,
    reason = "the values as the specification prints them"
)]
const INVERSE_DB: [f32; 256] = [
    1.0649863e-07, 1.1341951e-07, 1.2079015e-07, 1.2863978e-07,
    1.3699951e-07, 1.4590251e-07, 1.5538408e-07, 1.6548181e-07,
    1.7623575e-07, 1.8768855e-07, 1.9988561e-07, 2.1287530e-07,
    2.2670913e-07, 2.4144197e-07, 2.5713223e-07, 2.7384213e-07,
    2.9163793e-07, 3.1059021e-07, 3.3077411e-07, 3.5226968e-07,
    3.7516214e-07, 3.9954229e-07, 4.2550680e-07, 4.5315863e-07,
    4.8260743e-07, 5.1396998e-07, 5.4737065e-07, 5.8294187e-07,
    6.2082472e-07, 6.6116941e-07, 7.0413592e-07, 7.4989464e-07,
    7.9862701e-07, 8.5052630e-07, 9.0579828e-07, 9.6466216e-07,
    1.0273513e-06, 1.0941144e-06, 1.1652161e-06, 1.2409384e-06,
    1.3215816e-06, 1.4074654e-06, 1.4989305e-06, 1.5963394e-06,
    1.7000785e-06, 1.8105592e-06, 1.9282195e-06, 2.0535261e-06,
    2.1869758e-06, 2.3290978e-06, 2.4804557e-06, 2.6416497e-06,
    2.8133190e-06, 2.9961443e-06, 3.1908506e-06, 3.3982101e-06,
    3.6190449e-06, 3.8542308e-06, 4.1047004e-06, 4.3714470e-06,
    4.6555282e-06, 4.9580707e-06, 5.2802740e-06, 5.6234160e-06,
    5.9888572e-06, 6.3780469e-06, 6.7925283e-06, 7.2339451e-06,
    7.7040476e-06, 8.2047000e-06, 8.7378876e-06, 9.3057248e-06,
    9.9104632e-06, 1.0554501e-05, 1.1240392e-05, 1.1970856e-05,
    1.2748789e-05, 1.3577278e-05, 1.4459606e-05, 1.5399272e-05,
    1.6400004e-05, 1.7465768e-05, 1.8600792e-05, 1.9809576e-05,
    2.1096914e-05, 2.2467911e-05, 2.3928002e-05, 2.5482978e-05,
    2.7139006e-05, 2.8902651e-05, 3.0780908e-05, 3.2781225e-05,
    3.4911534e-05, 3.7180282e-05, 3.9596466e-05, 4.2169667e-05,
    4.4910090e-05, 4.7828601e-05, 5.0936773e-05, 5.4246931e-05,
    5.7772202e-05, 6.1526565e-05, 6.5524908e-05, 6.9783085e-05,
    7.4317983e-05, 7.9147585e-05, 8.4291040e-05, 8.9768747e-05,
    9.5602426e-05, 0.00010181521, 0.00010843174, 0.00011547824,
    0.00012298267, 0.00013097477, 0.00013948625, 0.00014855085,
    0.00015820453, 0.00016848555, 0.00017943469, 0.00019109536,
    0.00020351382, 0.00021673929, 0.00023082423, 0.00024582449,
    0.00026179955, 0.00027881276, 0.00029693158, 0.00031622787,
    0.00033677814, 0.00035866388, 0.00038197188, 0.00040679456,
    0.00043323036, 0.00046138411, 0.00049136745, 0.00052329927,
    0.00055730621, 0.00059352311, 0.00063209358, 0.00067317058,
    0.00071691700, 0.00076350630, 0.00081312324, 0.00086596457,
    0.00092223983, 0.00098217216, 0.0010459992, 0.0011139742,
    0.0011863665, 0.0012634633, 0.0013455702, 0.0014330129,
    0.0015261382, 0.0016253153, 0.0017309374, 0.0018434235,
    0.0019632195, 0.0020908006, 0.0022266726, 0.0023713743,
    0.0025254795, 0.0026895994, 0.0028643847, 0.0030505286,
    0.0032487691, 0.0034598925, 0.0036847358, 0.0039241906,
    0.0041792066, 0.0044507950, 0.0047400328, 0.0050480668,
    0.0053761186, 0.0057254891, 0.0060975636, 0.0064938176,
    0.0069158225, 0.0073652516, 0.0078438871, 0.0083536271,
    0.0088964928, 0.009474637, 0.010090352, 0.010746080,
    0.011444421, 0.012188144, 0.012980198, 0.013823725,
    0.014722068, 0.015678791, 0.016697687, 0.017782797,
    0.018938423, 0.020169149, 0.021479854, 0.022875735,
    0.024362330, 0.025945531, 0.027631618, 0.029427276,
    0.031339626, 0.033376252, 0.035545228, 0.037855157,
    0.040315199, 0.042935108, 0.045725273, 0.048696758,
    0.051861348, 0.055231591, 0.058820850, 0.062643361,
    0.066714279, 0.071049749, 0.075666962, 0.080584227,
    0.085821044, 0.091398179, 0.097337747, 0.10366330,
    0.11039993, 0.11757434, 0.12521498, 0.13335215,
    0.14201813, 0.15124727, 0.16107617, 0.17154380,
    0.18269168, 0.19456402, 0.20720788, 0.22067342,
    0.23501402, 0.25028656, 0.26655159, 0.28387361,
    0.30232132, 0.32196786, 0.34289114, 0.36517414,
    0.38890521, 0.41417847, 0.44109412, 0.46975890,
    0.50028648, 0.53279791, 0.56742212, 0.60429640,
    0.64356699, 0.68538959, 0.72993007, 0.77736504,
    0.82788260, 0.88168307, 0.9389798, 1.0,
]; // fixed: the specification's table

/// The setup of one floor 1.
pub(crate) struct Floor1 {
    /// The class of each partition.
    partition_class: Vec<u8>,
    /// Per class: dimensions, subclass bits, master book (when it has subclasses) and the books
    /// of its subclasses (`None` for a zero Y).
    classes: Vec<Class>,
    multiplier: i32,
    /// The X list in packet order.
    xs: Vec<u32>,
    /// The X list's order when sorted, and each point's low and high neighbour (section 9.2.4).
    sorted: Vec<usize>,
    neighbours: Vec<(usize, usize)>,
}

struct Class {
    dimensions: usize,
    subclass_bits: u32,
    master: Option<usize>,
    books: Vec<Option<usize>>,
}

/// The decoded Y values of one channel's floor in one packet.
pub(crate) struct FloorCurve {
    ys: Vec<i32>,
}

/// Reads a book number of 8 bits and checks it names a codebook.
fn book(r: &mut BitReader<'_>, books: usize, cut: Refusal) -> Result<usize, Refusal> {
    let b = r.read(8).ok_or(cut)? as usize;
    if b >= books {
        return Err("a floor names a codebook that does not exist");
    }
    Ok(b)
}

impl Floor1 {
    /// Reads the setup of a floor 1 (section 7.2.2).
    pub(crate) fn read(r: &mut BitReader<'_>, books: &[Codebook]) -> Result<Self, Refusal> {
        const CUT: Refusal = "the setup header ends inside a floor";
        let partitions = r.read(5).ok_or(CUT)? as usize;
        let mut partition_class = Vec::with_capacity(partitions);
        for _ in 0..partitions {
            partition_class.push(r.read(4).ok_or(CUT)? as u8);
        }
        let classes_count = partition_class
            .iter()
            .map(|&c| usize::from(c) + 1)
            .max()
            .unwrap_or(0);
        let mut classes = Vec::with_capacity(classes_count);
        for _ in 0..classes_count {
            let dimensions = r.read(3).ok_or(CUT)? as usize + 1;
            let subclass_bits = r.read(2).ok_or(CUT)?;
            let master = if subclass_bits > 0 {
                Some(book(r, books.len(), CUT)?)
            } else {
                None
            };
            let mut class_books = Vec::with_capacity(1 << subclass_bits);
            for _ in 0..1 << subclass_bits {
                let b = r.read(8).ok_or(CUT)? as usize;
                if b > books.len() {
                    return Err("a floor names a codebook that does not exist");
                }
                class_books.push(b.checked_sub(1));
            }
            classes.push(Class {
                dimensions,
                subclass_bits,
                master,
                books: class_books,
            });
        }
        let multiplier = r.read(2).ok_or(CUT)?.cast_signed() + 1;
        let range_bits = r.read(4).ok_or(CUT)?;
        let mut xs = vec![0, 1 << range_bits];
        for &class in &partition_class {
            for _ in 0..classes[usize::from(class)].dimensions {
                if xs.len() >= MAX_POINTS {
                    return Err("a floor has more than 65 points");
                }
                xs.push(r.read(range_bits).ok_or(CUT)?);
            }
        }
        let mut sorted: Vec<usize> = (0..xs.len()).collect();
        sorted.sort_by_key(|&i| xs[i]);
        if sorted.windows(2).any(|w| xs[w[0]] == xs[w[1]]) {
            return Err("a floor repeats an X value");
        }
        let neighbours = (0..xs.len())
            .map(|i| {
                let low = (0..i)
                    .filter(|&n| xs[n] < xs[i])
                    .max_by_key(|&n| xs[n])
                    .unwrap_or(0);
                let high = (0..i)
                    .filter(|&n| xs[n] > xs[i])
                    .min_by_key(|&n| xs[n])
                    .unwrap_or(0);
                (low, high)
            })
            .collect();
        Ok(Self {
            partition_class,
            classes,
            multiplier,
            xs,
            sorted,
            neighbours,
        })
    }

    /// Reads one channel's floor from an audio packet (section 7.2.3); `None` when the channel
    /// is unused in this packet (its flag is clear, or the packet ends inside the floor).
    pub(crate) fn decode(&self, r: &mut BitReader<'_>, books: &[Codebook]) -> Option<FloorCurve> {
        if !r.flag()? {
            return None;
        }
        let range = RANGES[(self.multiplier - 1) as usize];
        let bits = ilog(range as u32 - 1);
        let mut ys = Vec::with_capacity(self.xs.len());
        ys.push(r.read(bits)?.cast_signed());
        ys.push(r.read(bits)?.cast_signed());
        for &class in &self.partition_class {
            let class = &self.classes[usize::from(class)];
            let mask = (1u32 << class.subclass_bits) - 1;
            let mut cval = match class.master {
                Some(master) => books[master].decode(r)?,
                None => 0,
            };
            for _ in 0..class.dimensions {
                let y = match class.books[(cval & mask) as usize] {
                    Some(b) => books[b].decode(r)?.cast_signed(),
                    None => 0,
                };
                cval >>= class.subclass_bits;
                ys.push(y);
            }
        }
        Some(FloorCurve { ys })
    }

    /// Synthesises the curve of `curve` (section 7.2.4) and multiplies it into `spectrum`, whose
    /// length is half the block.
    pub(crate) fn apply(&self, curve: &FloorCurve, spectrum: &mut [f32]) {
        let range = RANGES[(self.multiplier - 1) as usize];
        let n = self.xs.len().min(curve.ys.len());
        let mut final_y = vec![0i32; n];
        let mut used = vec![false; n];
        // Step 1: unwrap each Y against the line through its neighbours.
        for i in 0..n.min(2) {
            final_y[i] = curve.ys[i];
            used[i] = true;
        }
        for i in 2..n {
            let (low, high) = self.neighbours[i];
            let predicted = render_point(
                self.xs[low].cast_signed(),
                final_y[low],
                self.xs[high].cast_signed(),
                final_y[high],
                self.xs[i].cast_signed(),
            );
            let value = curve.ys[i];
            let high_room = range - predicted;
            let low_room = predicted;
            let room = 2 * high_room.min(low_room);
            if value == 0 {
                final_y[i] = predicted;
                continue;
            }
            used[low] = true;
            used[high] = true;
            used[i] = true;
            final_y[i] = if value >= room {
                if high_room > low_room {
                    value - low_room + predicted
                } else {
                    predicted - value + high_room - 1
                }
            } else if value % 2 == 1 {
                predicted - (value + 1) / 2
            } else {
                predicted + value / 2
            };
        }
        // Step 2: lines between the used points in X order, then the table.
        let len = i32::try_from(spectrum.len()).unwrap_or(i32::MAX);
        let mut lx = 0i32;
        let mut ly = final_y
            .first()
            .map_or(0, |y| y.clamp(&0, &(range - 1)) * self.multiplier);
        for &i in self.sorted.iter().skip(1) {
            if i >= n || !used[i] {
                continue;
            }
            let hy = final_y[i].clamp(0, range - 1) * self.multiplier;
            let hx = self.xs[i].cast_signed();
            render_line(lx, ly, hx, hy, spectrum);
            lx = hx;
            ly = hy;
        }
        if lx < len {
            render_line(lx, ly, len, ly, spectrum);
        }
    }
}

/// `render_point` (section 9.2.6): Y at `x` on the line from (x0, y0) to (x1, y1), in integers.
fn render_point(x0: i32, y0: i32, x1: i32, y1: i32, x: i32) -> i32 {
    let dy = y1 - y0;
    let adx = (x1 - x0).max(1);
    let off = dy.abs() * (x - x0) / adx;
    if dy < 0 {
        y0 - off
    } else {
        y0 + off
    }
}

/// `render_line` (section 9.2.7) from (x0, y0) to (x1, y1), x1 excluded, multiplying each point
/// of `v` below its length by the inverse dB value of the line's Y.
fn render_line(x0: i32, y0: i32, x1: i32, y1: i32, v: &mut [f32]) {
    let dy = y1 - y0;
    let adx = x1 - x0;
    if adx <= 0 {
        return;
    }
    let base = dy / adx;
    let sy = if dy < 0 { base - 1 } else { base + 1 };
    let ady = dy.abs() - base.abs() * adx;
    let mut y = y0;
    let mut err = 0;
    let end = x1.min(i32::try_from(v.len()).unwrap_or(i32::MAX));
    for x in x0..end {
        if x > x0 {
            err += ady;
            if err >= adx {
                err -= adx;
                y += sy;
            } else {
                y += base;
            }
        }
        if x >= 0 {
            v[x as usize] *= INVERSE_DB[y.clamp(0, 255) as usize];
        }
    }
}
