/* The caller and the verified archive snapshots have stable suffixes in
   both linkers. Keep their writable objects off libc and gate pages. */
SECTIONS
{
  .vesper_host ALIGN(CONSTANT(MAXPAGESIZE)) :
  {
    HIDDEN(__vesper_host_start = .);
    *vesper.o(.data .data.* .bss .bss.* COMMON)
    *vesper-dependencies-*.o(.data .data.* .bss .bss.* COMMON)
    . = ALIGN(CONSTANT(MAXPAGESIZE));
    HIDDEN(__vesper_host_end = .);
  }
  .vesper_foreign ALIGN(CONSTANT(MAXPAGESIZE)) :
  {
    HIDDEN(__vesper_foreign_start = .);
    *.bridge.*.a:*(.data .data.* .bss .bss.* COMMON)
    . = ALIGN(CONSTANT(MAXPAGESIZE));
    HIDDEN(__vesper_foreign_end = .);
  }
}
INSERT BEFORE .data;
