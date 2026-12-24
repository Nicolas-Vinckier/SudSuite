//! Réduction du nombre de couleurs par coupe médiane.

use std::collections::HashMap;

use image::RgbaImage;

type Color = [u8; 4];

/// Couleurs voisines regroupées : 6 bits par canal suffisent pour choisir la palette.
fn bucket(color: Color) -> Color {
    if color[3] == 0 {
        [0; 4]
    } else {
        color.map(|value| value >> 2)
    }
}

#[derive(Clone, Copy)]
struct Group {
    key: Color,
    count: u64,
    sum: [u64; 4],
}

/// Canal le plus étendu d'une boîte, avec un poids pour choisir la prochaine coupe.
fn widest(groups: &[Group]) -> (u64, usize) {
    let population: u64 = groups.iter().map(|group| group.count).sum();
    (0..4)
        .map(|channel| {
            let values = groups.iter().map(|group| group.key[channel]);
            let extent = values.clone().max().unwrap_or(0) - values.min().unwrap_or(0);
            // Racine : une grande zone unie ne prend pas toute la palette.
            let weight = f64::from(extent).powi(2) * (population as f64).sqrt();
            (weight as u64, channel)
        })
        .max()
        .unwrap_or_default()
}

fn split(mut groups: Vec<Group>, channel: usize) -> (Vec<Group>, Vec<Group>) {
    groups.sort_unstable_by_key(|group| (group.key[channel], group.key));
    let half = groups.iter().map(|group| group.count).sum::<u64>() / 2;
    let mut seen = 0;
    let position = groups.iter().position(|group| {
        seen += group.count;
        seen > half
    });
    let position = position.unwrap_or(0).clamp(1, groups.len() - 1);
    let end = groups.split_off(position);
    (groups, end)
}

/// Renvoie la palette (`colors` entrées au plus) et l'indice de chaque pixel.
pub fn reduce(image: &RgbaImage, colors: usize) -> (Vec<Color>, Vec<u8>) {
    let colors = colors.clamp(1, 256);
    // Déjà assez peu de couleurs : aucune perte.
    let mut exact: HashMap<Color, u8> = HashMap::new();
    for pixel in image.pixels() {
        let next = exact.len();
        if !exact.contains_key(&pixel.0) {
            if next == colors {
                exact.clear();
                break;
            }
            exact.insert(pixel.0, next as u8);
        }
    }
    if !exact.is_empty() {
        let mut palette = vec![[0; 4]; exact.len()];
        exact
            .iter()
            .for_each(|(color, index)| palette[usize::from(*index)] = *color);
        return (
            palette,
            image.pixels().map(|pixel| exact[&pixel.0]).collect(),
        );
    }

    let mut groups: HashMap<Color, Group> = HashMap::new();
    for pixel in image.pixels() {
        let key = bucket(pixel.0);
        let group = groups.entry(key).or_insert(Group {
            key,
            count: 0,
            sum: [0; 4],
        });
        group.count += 1;
        if pixel.0[3] > 0 {
            (0..4).for_each(|channel| group.sum[channel] += u64::from(pixel.0[channel]));
        }
    }
    let mut groups: Vec<Group> = groups.into_values().collect();
    groups.sort_unstable_by_key(|group| group.key);
    let mut boxes = vec![(widest(&groups), groups)];
    while boxes.len() < colors {
        let Some(index) = (0..boxes.len())
            .filter(|index| boxes[*index].1.len() > 1)
            .max_by_key(|index| boxes[*index].0 .0)
        else {
            break;
        };
        let ((_, channel), groups) = boxes.swap_remove(index);
        let (start, end) = split(groups, channel);
        boxes.push((widest(&start), start));
        boxes.push((widest(&end), end));
    }
    let mut palette = Vec::with_capacity(boxes.len());
    let mut indices = HashMap::new();
    for (index, (_, groups)) in boxes.iter().enumerate() {
        let count: u64 = groups.iter().map(|group| group.count).sum();
        palette.push(std::array::from_fn(|channel| {
            let sum: u64 = groups.iter().map(|group| group.sum[channel]).sum();
            ((sum + count / 2) / count) as u8
        }));
        groups.iter().for_each(|group| {
            indices.insert(group.key, index as u8);
        });
    }
    (
        palette,
        image
            .pixels()
            .map(|pixel| indices[&bucket(pixel.0)])
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use image::Rgba;

    use super::*;

    #[test]
    fn palette_exacte_puis_reduite() {
        let image = RgbaImage::from_fn(64, 64, |x, y| {
            Rgba([x as u8 * 4, y as u8 * 4, 128, if x == 0 { 0 } else { 255 }])
        });
        let few = RgbaImage::from_fn(64, 64, |x, _| Rgba([x as u8 / 16, 0, 0, 255]));
        let (palette, indices) = reduce(&few, 4);
        assert!(few
            .pixels()
            .zip(&indices)
            .all(|(pixel, index)| pixel.0 == palette[usize::from(*index)]));
        for colors in [2, 17, 256] {
            let (palette, indices) = reduce(&image, colors);
            assert_eq!(palette.len(), colors);
            assert_eq!(indices.len(), 64 * 64);
        }
        let (palette, indices) = reduce(&image, 256);
        let error: u64 = image
            .pixels()
            .zip(&indices)
            .filter(|(pixel, _)| pixel.0[3] > 0)
            .flat_map(|(pixel, index)| {
                (0..3).map(move |channel| (pixel.0[channel], *index, channel))
            })
            .map(|(value, index, channel)| {
                u64::from(value.abs_diff(palette[usize::from(index)][channel]))
            })
            .sum();
        assert!(error / (64 * 64 * 3) < 8, "{error}");
    }
}
