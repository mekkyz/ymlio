//! Positions as JavaScript counts them, in UTF-16 code units.

pub(crate) struct Units {
    /// The unit of each byte offset, `None` for ASCII text, where both are the same.
    units: Option<Vec<u32>>,
}

impl Units {
    pub(crate) fn new(text: &str) -> Units {
        if text.is_ascii() {
            return Units { units: None };
        }
        let mut units = Vec::with_capacity(text.len() + 1);
        let mut unit = 0;
        for character in text.chars() {
            units.extend(std::iter::repeat_n(unit, character.len_utf8()));
            unit += if character.len_utf16() == 2 { 2 } else { 1 };
        }
        units.push(unit);
        Units { units: Some(units) }
    }

    pub(crate) fn at(&self, byte: usize) -> usize {
        match &self.units {
            None => byte,
            Some(units) => units.get(byte).or(units.last()).map_or(0, |unit| *unit as usize),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Units;

    #[test]
    fn places_are_counted_like_in_javascript() {
        let text = "aü🎉b";
        let units = Units::new(text);
        let places: Vec<usize> = text.char_indices().map(|(at, _)| units.at(at)).collect();
        assert_eq!(places, [0, 1, 2, 4]);
        assert_eq!(units.at(text.len()), 5);
        assert_eq!(units.at(99), 5);
        assert_eq!(Units::new("abc").at(2), 2);
    }
}
