use super::Builder;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::lines) struct BuilderMemory {
    pub(in crate::lines) boxed: usize,
    pub(in crate::lines) buffers: usize,
    pub(in crate::lines) spare: usize,
}

pub(in crate::lines) fn builder_memory(builder: &Builder) -> BuilderMemory {
    assert!(builder.ids.is_empty(), "the memory fixture has no styles");
    let (mut buffers, mut spare) = (0usize, 0usize);
    for bytes in [
        &builder.text,
        &builder.runs,
        &builder.layout,
        &builder.ends,
        &builder.palette,
        &builder.offsets,
    ] {
        buffers += bytes.capacity();
        spare += bytes.capacity() - bytes.len();
    }
    let styles = &builder.styles;
    buffers += styles.capacity() * std::mem::size_of::<u32>();
    spare += (styles.capacity() - styles.len()) * std::mem::size_of::<u32>();
    BuilderMemory {
        boxed: std::mem::size_of::<Builder>(),
        buffers,
        spare,
    }
}
