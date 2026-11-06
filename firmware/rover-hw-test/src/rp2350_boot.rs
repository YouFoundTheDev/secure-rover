use embassy_rp::block::{item_image_type_exe, item_vector_table, Architecture, Block, Security};

pub const VECTOR_TABLE_ADDR: u32 = 0x1000_0100;

#[unsafe(link_section = ".start_block")]
#[used]
pub static IMAGE_DEF: Block<3> = Block::new([
    item_image_type_exe(Security::Secure, Architecture::Arm),
    item_vector_table(VECTOR_TABLE_ADDR)[0],
    item_vector_table(VECTOR_TABLE_ADDR)[1],
]);
