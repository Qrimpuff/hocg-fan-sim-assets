//! Makes the codes of the card images for the network that reads photos of cards (see
//! [`hocg_fan_sim_assets_model::card_codes`]).
//!
//! It is a small convolutional neural network, trained in hocg-deck-convert (`detector/`), where
//! `export_coder.py` writes its weights in `card_code.bin`. It must be the one the apps read photos
//! with: with other weights, the file of the codes needs another version.

use std::sync::LazyLock;

use hocg_fan_sim_assets_model::card_codes::{CODE, CardCode};
use image::{RgbImage, imageops};

const WEIGHTS: &[u8] = include_bytes!("card_code.bin");

/// The size of the picture of a card given to the network.
const WIDTH: usize = 128;
const HEIGHT: usize = 176;
/// The card is reduced to this size first, its shape is a bit different.
const CARD_WIDTH: u32 = 128;
const CARD_HEIGHT: u32 = 179;
/// The height of a card, and how much there is around it in the picture, in card widths.
const CARD_RATIO: f32 = 88.0 / 63.0;
const MARGIN: f32 = 0.03;
/// Images of other shapes are not of a whole card (height for a width of 1).
const SHAPES: std::ops::Range<f32> = 1.33..1.46;
/// The colors, and whether the card is seen there (it always is).
const CHANNELS: usize = 4;

/// The code of a card image, `None` if it doesn't have the shape of a card.
pub fn card_code(img: &RgbImage) -> Option<CardCode> {
    static NETWORK: LazyLock<Network> =
        LazyLock::new(|| Network::parse(WEIGHTS).expect("the weights are built in"));

    if !SHAPES.contains(&(img.height() as f32 / img.width() as f32)) {
        return None;
    }
    let out = NETWORK.run(picture(img));
    let mut code = [0; CODE];
    for (i, &value) in out.data.iter().enumerate() {
        code[i / 8] |= u8::from(value > 0.0) << (i % 8);
    }
    Some(code)
}

/// The picture of a card with a bit around it (its edges, repeated), always in the same light.
fn picture(img: &RgbImage) -> Values {
    let filter = imageops::FilterType::Lanczos3;
    let card = imageops::resize(img, CARD_WIDTH, CARD_HEIGHT, filter);
    // where each place of the picture is on the card: the pixels before and after, and how close
    // it is to the second one
    let places = |size: usize, length: f32, pixels: u32| -> Vec<(u32, u32, f32)> {
        (0..size)
            .map(|i| {
                let at = (i as f32 + 0.5) / size as f32 * (length + 2.0 * MARGIN) - MARGIN;
                let last = (pixels - 1) as f32;
                let at = (at / length * pixels as f32 - 0.5).clamp(0.0, last);
                (at as u32, (at as u32 + 1).min(pixels - 1), at.fract())
            })
            .collect()
    };
    let columns = places(WIDTH, 1.0, CARD_WIDTH);
    let mut colors = Vec::with_capacity(WIDTH * HEIGHT);
    for (top, bottom, down) in places(HEIGHT, CARD_RATIO, CARD_HEIGHT) {
        for &(left, right, across) in &columns {
            colors.push(std::array::from_fn::<f32, 3, _>(|c| {
                let at = |x, y| f32::from(card.get_pixel(x, y).0[c]) / 127.5 - 1.0;
                let mix = |y| at(left, y) * (1.0 - across) + at(right, y) * across;
                mix(top) * (1.0 - down) + mix(bottom) * down
            }));
        }
    }

    let light = |color: &[f32; 3]| f64::from(color.iter().sum::<f32>()) / 3.0;
    let count = colors.len() as f64;
    let middle = colors.iter().map(light).sum::<f64>() / count;
    let squares = colors.iter().map(|c| (light(c) - middle).powi(2));
    let spread = (squares.sum::<f64>() / count).sqrt().max(0.06) as f32;
    let even = |v: f32| ((v - middle as f32) / spread / 2.0).clamp(-2.0, 2.0);
    Values {
        width: WIDTH,
        height: HEIGHT,
        channels: CHANNELS,
        data: (colors.into_iter())
            .flat_map(|[r, g, b]| [even(r), even(g), even(b), 1.0])
            .collect(),
    }
}

/// The values of a layer: row by row, the channels of a place together.
struct Values {
    width: usize,
    height: usize,
    channels: usize,
    data: Vec<f32>,
}

struct Network {
    first: First,
    blocks: Vec<Block>,
    code: Across,
}

/// The first layer: all the colors around each place, every 2 places.
struct First {
    /// by output, then by place of the kernel, then by color
    weights: Vec<f32>,
    bias: Vec<f32>,
}

/// Around each place, a channel at a time, then across the channels.
struct Block {
    kernel: usize,
    stride: usize,
    /// by place of the kernel, then by channel
    around: Vec<f32>,
    across: Across,
    /// what comes in is added to what comes out
    is_added: bool,
}

/// All the channels of a place.
struct Across {
    outputs: usize,
    /// by input, then by output
    weights: Vec<f32>,
    bias: Vec<f32>,
}

impl Network {
    /// Reads the weights, `None` if they are something else.
    fn parse(bytes: &[u8]) -> Option<Self> {
        let mut weights = Weights(bytes.strip_prefix(b"HCC1")?);
        let channels = weights.sizes::<4>()?;
        let (repeated, kernels) = (weights.sizes::<3>()?, weights.sizes::<3>()?);
        let [outputs] = weights.sizes()?;
        let first = First {
            weights: weights.halves(channels[0] * 9 * CHANNELS)?,
            bias: weights.halves(channels[0])?,
        };
        let mut blocks = vec![];
        for i in 0..3 {
            let (from, to) = (channels[i], channels[i + 1]);
            blocks.push(weights.block(from, to, kernels[i], 2)?);
            for _ in 0..repeated[i] {
                blocks.push(weights.block(to, to, kernels[i], 1)?);
            }
        }
        let code = weights.across(channels[3], outputs)?;
        weights.0.is_empty().then_some(Self {
            first,
            blocks,
            code,
        })
    }

    fn run(&self, picture: Values) -> Values {
        let mut values = self.first.run(&picture);
        for block in &self.blocks {
            values = block.run(values);
        }
        self.code.run(&values)
    }
}

impl First {
    fn run(&self, input: &Values) -> Values {
        let (width, height) = (input.width.div_ceil(2), input.height.div_ceil(2));
        let channels = self.bias.len();
        let mut data = Vec::with_capacity(width * height * channels);
        for y in 0..height {
            for x in 0..width {
                // (there are zeros out of the picture)
                let mut around = [0.0; 9 * CHANNELS];
                for (k, around) in around.as_chunks_mut::<CHANNELS>().0.iter_mut().enumerate() {
                    if let Some(at) = input.at(x * 2 + k % 3, y * 2 + k / 3, 1) {
                        around.copy_from_slice(at);
                    }
                }
                let outputs = self.weights.chunks_exact(around.len()).zip(&self.bias);
                data.extend(outputs.map(|(weights, bias)| {
                    let sum: f32 = weights.iter().zip(&around).map(|(w, v)| w * v).sum();
                    (sum + bias).max(0.0)
                }));
            }
        }
        Values {
            width,
            height,
            channels,
            data,
        }
    }
}

impl Block {
    fn run(&self, input: Values) -> Values {
        let channels = input.channels;
        let mut around = Values {
            width: input.width.div_ceil(self.stride),
            height: input.height.div_ceil(self.stride),
            channels,
            data: vec![],
        };
        around.data = vec![0.0; around.width * around.height * channels];
        for (i, out) in around.data.chunks_exact_mut(channels).enumerate() {
            let (x, y) = (
                i % around.width * self.stride,
                i / around.width * self.stride,
            );
            for (k, weights) in self.around.chunks_exact(channels).enumerate() {
                let (dx, dy) = (k % self.kernel, k / self.kernel);
                if let Some(at) = input.at(x + dx, y + dy, self.kernel / 2) {
                    for ((out, w), v) in out.iter_mut().zip(weights).zip(at) {
                        *out += w * v;
                    }
                }
            }
        }
        let mut out = self.across.run(&around);
        for value in &mut out.data {
            *value = value.max(0.0);
        }
        if self.is_added {
            for (value, before) in out.data.iter_mut().zip(&input.data) {
                *value += before;
            }
        }
        out
    }
}

impl Across {
    fn run(&self, input: &Values) -> Values {
        let mut data = Vec::with_capacity(input.width * input.height * self.outputs);
        for from in input.data.chunks_exact(input.channels) {
            let start = data.len();
            data.extend(&self.bias);
            let out = &mut data[start..];
            for (value, weights) in from.iter().zip(self.weights.chunks_exact(self.outputs)) {
                for (out, w) in out.iter_mut().zip(weights) {
                    *out += w * value;
                }
            }
        }
        Values {
            channels: self.outputs,
            data,
            ..*input
        }
    }
}

impl Values {
    /// The channels of a place, counted from `before` places out of the top left corner, `None` out
    /// of the picture.
    fn at(&self, x: usize, y: usize, before: usize) -> Option<&[f32]> {
        let (x, y) = (x.checked_sub(before)?, y.checked_sub(before)?);
        let is_inside = x < self.width && y < self.height;
        is_inside.then(|| &self.data[(y * self.width + x) * self.channels..][..self.channels])
    }
}

/// The weights still to read.
struct Weights<'a>(&'a [u8]);

impl Weights<'_> {
    fn numbers(&mut self, count: usize) -> Option<impl Iterator<Item = u16>> {
        let (bytes, rest) = self.0.split_at_checked(count * 2)?;
        self.0 = rest;
        Some(
            bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes(*b)),
        )
    }

    fn sizes<const N: usize>(&mut self) -> Option<[usize; N]> {
        let sizes: Vec<_> = self.numbers(N)?.map(usize::from).collect();
        sizes.try_into().ok()
    }

    fn halves(&mut self, count: usize) -> Option<Vec<f32>> {
        Some(self.numbers(count)?.map(from_half).collect())
    }

    /// Weights saved by output, then by input, the other way around.
    fn turned(&mut self, inputs: usize, outputs: usize) -> Option<Vec<f32>> {
        let saved = self.halves(inputs * outputs)?;
        let by_input = (0..inputs).flat_map(|i| (0..outputs).map(move |o| (i, o)));
        Some(by_input.map(|(i, o)| saved[o * inputs + i]).collect())
    }

    fn across(&mut self, inputs: usize, outputs: usize) -> Option<Across> {
        Some(Across {
            outputs,
            weights: self.turned(inputs, outputs)?,
            bias: self.halves(outputs)?,
        })
    }

    fn block(&mut self, from: usize, to: usize, kernel: usize, stride: usize) -> Option<Block> {
        Some(Block {
            kernel,
            stride,
            around: self.turned(kernel * kernel, from)?,
            across: self.across(from, to)?,
            is_added: from == to && stride == 1,
        })
    }
}

/// A number of 16 bits (they are never infinite here).
fn from_half(bits: u16) -> f32 {
    let (sign, rest) = (u32::from(bits & 0x8000) << 16, u32::from(bits & 0x7fff));
    // (the exponent is off by 112, except for the smallest ones)
    let value = f32::from_bits(rest << 13) * f32::from_bits((127 + 112) << 23);
    f32::from_bits(value.to_bits() | sign)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hocg_fan_sim_assets_model::card_codes::FILE_NAME;
    use sha2::{Digest, Sha256};

    /// Codes only go with the network they were made for: apps already released would misread the
    /// cards with others. New weights need a new version in the name of the file of the codes, then
    /// both are changed here.
    #[test]
    fn new_weights_need_a_new_file() {
        let digest = Sha256::digest(WEIGHTS);
        let digest: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            (FILE_NAME, digest.as_str()),
            (
                "hocg_card_codes_v1.bin",
                "fca083c6154f6ac94730fa5b3240140edb391fc6d707cc6c03f6005c43c30a4c"
            ),
            "the weights and the version of the file must change together"
        );
    }

    #[test]
    fn halves_are_read() {
        let halves = [0x3c00, 0xc000, 0x3555, 0x0001, 0x8000].map(from_half);
        assert_eq!(halves[..2], [1.0, -2.0]);
        assert!((halves[2] - 1.0 / 3.0).abs() < 1e-4);
        assert_eq!(halves[3], 2f32.powi(-24));
        assert_eq!(halves[4], 0.0);
    }

    /// The codes of the network where it was trained. Its weights are not rounded there, and the
    /// images not reduced in quite the same way: some bits differ, about 1 out of 500.
    #[test]
    fn codes_are_the_ones_of_the_training() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/card_images");
        let expected = include_bytes!("../tests/fixtures/card_codes.bin");
        let names = ["hBP09-105_U", "hY01-001_C", "EN_hBP01-007_OUR_c"];
        for (name, expected) in names.iter().zip(expected.as_chunks::<CODE>().0) {
            let image = image::open(format!("{folder}/{name}.webp")).unwrap();
            let code = card_code(&image.into_rgb8()).unwrap();
            let differences = code.iter().zip(expected).map(|(a, b)| (a ^ b).count_ones());
            let differences: u32 = differences.sum();
            assert!(differences <= 28, "{name}: {differences} of {}", CODE * 8);
        }
    }

    #[test]
    fn only_whole_cards_have_a_code() {
        assert!(card_code(&RgbImage::new(100, 100)).is_none());
        assert!(card_code(&RgbImage::new(140, 100)).is_none());
        assert!(card_code(&RgbImage::new(63, 88)).is_some());
    }
}
