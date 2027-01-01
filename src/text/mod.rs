//! Text layer: Unicode normalization and German tokenizer.

pub mod compounds;
pub mod format;
pub mod hash;
pub mod lemma_match;
pub mod normalize;
pub mod sentences;
pub mod separable_verbs;
pub mod tokenize;
pub mod verb_forms;

pub use compounds::{
    candidate_keys, is_compound_candidate, split_compound, PartMeta, MAX_COMPOUND_CHARS,
    MIN_COMPOUND_CHARS, MIN_PART_CHARS,
};
pub use hash::{stable_hash_hex, StableHasher};
pub use lemma_match::{
    canonical_lemma_display, decide_candidate, pos_key_to_tag, pos_matches, pos_matches_key_tag,
    pos_matches_strict, select_candidate, LemmaCandidate, LinkDecision, LinkReason,
};
pub use normalize::{normalize_key, normalize_text};
pub use format::{
    format_class, normalize_segments, paragraph_ranges, BlockKind, BlockMark, FormatRun,
    StyledBuilder, StyledText, FMT_BOLD, FMT_CODE, FMT_ITALIC, FMT_SMALLCAPS, FMT_STRIKE, FMT_SUB,
    FMT_SUPER, FMT_UNDERLINE,
};
pub use sentences::{
    is_sentence_closer, is_sentence_final, split_sentence_ranges, split_sentences,
    ABBREVIATION_WORDS, MONTHS,
};
pub use separable_verbs::{
    find_candidates as find_separable_candidates, find_imperative_prefix,
    Candidate as SeparableCandidate,
};
pub use tokenize::{
    is_single_word, segment, segment_keys, tokenize_with_offsets, word_tokens, Segment,
    SegmentKind, WordToken,
};
pub use verb_forms::{base_verb_candidates, imperative_base_candidates};
