SECTIONS
{
  .start_block ORIGIN(START_BLOCK) :
  {
    KEEP(*(.start_block));
    . = ORIGIN(START_BLOCK) + LENGTH(START_BLOCK);
  } > START_BLOCK
}
INSERT BEFORE .vector_table;
