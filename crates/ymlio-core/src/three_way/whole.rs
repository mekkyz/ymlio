//! The documents of three whole texts.

use super::align::pair_documents;
use super::outline::Region;
use super::side::{Side, Source, Three};
use super::steps::{Step, divide, steps};
use super::weave::{Unclear, Weaver};
use super::writer::{Piece, Writer};
use crate::lines::{line_start_of_text, next_line, slice};
use crate::text::Span;
use crate::tree::{NodeId, TokenKind};

type Result<Value = ()> = std::result::Result<Value, Unclear>;

/// One document with everything up to the next one.
#[derive(Clone, Copy, Debug)]
struct Document {
    root: NodeId,
    span: Span,
    /// The end of its last line with `---` or with the anchor of the whole value.
    head_end: usize,
    /// The start of the `...`
    tail_start: usize,
}

impl Document {
    fn all(source: &Source) -> Option<Vec<Document>> {
        let (tree, text) = (source.tree, source.text);
        let tokens = tree.tokens();
        let mut documents: Vec<Document> = Vec::new();
        for (number, document) in tree.documents().iter().enumerate() {
            let root = document.root?;
            let mark = tokens
                .iter()
                .skip(tokens.partition_point(|token| token.span.start < document.span.start))
                .take_while(|_| document.has_start_mark)
                .find(|token| token.kind == TokenKind::DocumentStart)
                .map(|token| token.span);
            let start = if number == 0 {
                0
            } else if source.places.has_directives(number) {
                return None;
            } else {
                line_start_of_text(text, mark?.start as usize)
            };
            if let Some(previous) = documents.last_mut() {
                if previous.tail_start < previous.span.end as usize {
                    return None;
                }
                previous.span.end = Span::new(start, start).start;
                previous.tail_start = start;
            }
            let node = tree.node(root);
            let properties = [node.anchor, node.tag]
                .into_iter()
                .flatten()
                .chain(mark)
                .map(|span| span.end)
                .max();
            let end = tokens
                .iter()
                .skip(tokens.partition_point(|token| token.span.start < node.span.end));
            let end_mark = end
                .take_while(|_| document.has_end_mark)
                .find(|token| token.kind == TokenKind::DocumentEnd);
            documents.push(Document {
                root,
                span: Span::new(start, text.len()),
                head_end: properties.map_or(start, |end| next_line(text, end as usize)),
                tail_start: end_mark.map_or(text.len(), |token| token.span.start as usize),
            });
        }
        Some(documents)
    }
}

impl Weaver<'_, '_> {
    /// Merges three whole texts.
    pub(super) fn whole(&self, writer: &mut Writer) -> Result {
        let documents = self.sources.map(Document::all).all().ok_or(Unclear)?;
        let (ours, theirs) = pair_documents(self.sources);
        for step in steps(documents.as_ref().map(Vec::len), &ours, &theirs) {
            let gap = match step {
                Step::Same(place) => {
                    let same = documents.as_ref().zip(place);
                    let same = same.map(|(documents, place)| documents.get(place).copied());
                    self.document(same.all().ok_or(Unclear)?, writer)?;
                    continue;
                }
                Step::Gap(gap) => gap,
            };
            for part in divide(&gap, &ours, &theirs) {
                let spans = documents.as_ref().zip(part).map(|(documents, range)| {
                    let found = documents.get(range).unwrap_or_default();
                    let (first, last) = (found.first(), found.last());
                    let span = first.zip(last).map(|(first, last)| Span {
                        start: first.span.start,
                        end: last.span.end,
                    });
                    span.unwrap_or_default()
                });
                self.text_of(spans, writer);
            }
        }
        Ok(())
    }

    /// Takes the text of the side that changed it, or makes a conflict of it.
    fn text_of(&self, spans: Three<Span>, writer: &mut Writer) {
        let texts = self.sources.zip(spans).map(|(source, span)| source.tree.raw(span));
        match texts.decide() {
            Some(side) if texts.of(side).is_empty() => {}
            Some(side) => writer.push(Piece::Text(texts.of(side).to_string())),
            None => writer.push(Piece::Undecided {
                texts: texts.map(String::from),
                from: spans,
            }),
        }
    }

    fn document(&self, documents: Three<Document>, writer: &mut Writer) -> Result {
        let whole = documents.map(|document| document.span);
        let texts = self.sources.zip(whole).map(|(source, span)| source.tree.raw(span));
        if texts.decide().is_some() {
            self.text_of(whole, writer);
            return Ok(());
        }
        let mark = writer.mark();
        if self.inside_document(documents, writer).is_ok() {
            return Ok(());
        }
        writer.go_back(mark);
        let meanings = self.sources.zip(documents).map(|(source, document)| {
            let (start, end) = (document.span.start as usize, document.span.end as usize);
            (source.meaning(document.root), source.comments(start, end))
        });
        let side = meanings.decide().ok_or(Unclear)?;
        writer.push(Piece::Layout {
            text: texts.of(side).to_string(),
            from: whole,
            lost: side.other(),
        });
        Ok(())
    }

    fn inside_document(&self, documents: Three<Document>, writer: &mut Writer) -> Result {
        let regions = self.sources.zip(documents);
        let regions = regions
            .map(|(source, document)| Region::new(source, document.root, document.head_end, document.tail_start));
        let regions = regions.all().ok_or(Unclear)?;
        let lines = |from: Three<usize>, to: Three<usize>, writer: &mut Writer| {
            let texts = self
                .sources
                .zip(from.zip(to))
                .map(|(source, (from, to))| slice(source.text, from, to));
            self.lines(texts, from, Three::new(0, 0, 0), 0, writer);
        };
        let starts = documents.map(|document| document.span.start as usize);
        lines(starts, documents.map(|document| document.head_end), writer);
        let columns = regions.as_ref().map(|region| region.column);
        if columns.decide().is_none() {
            let from = documents.map(|document| document.span);
            writer.lost_columns.push((from, Side::Theirs));
        }
        let column = columns.of(columns.decide().unwrap_or(Side::Ours));
        self.region(regions.as_ref(), column, writer, 0)?;
        let ends = documents.map(|document| document.span.end as usize);
        lines(documents.map(|document| document.tail_start), ends, writer);
        Ok(())
    }
}
