---
title: Compiler architecture
description: The forward frontend, package interfaces, checked MIR, generic ABI, and publication budgets for a runnable debug build.
---

# Compiler architecture

A runnable build must not wait on an SMT solver. The compiler checks types, ownership and resource limits before publication; the verifier consumes obligations separately. A proof can change executable code only in an explicitly certified release build.

## §8. Go-Speed Compiler Architecture, Layout-Descriptor ABI & Budgets

### 8.1 Single-Pass Forward Frontend (R46, R47)
- **Pipeline:**
  1. lex;
  2. LL(1) parse, with zero backtracking, no symbol lookup, no comptime, and a nesting cap of 128 (P090);
  3. resolve;
  4. first-order typing, modes and Tier 0;
  5. checked MIR;
  6. codegen.
- **No SMT in `bl check` or `bl build`.**
- **Parallelism.** Packages are processed in parallel in DAG order. Items within a package are processed in parallel once their signatures are known.

### 8.2 Latency Budgets & Honest BPE Token Protocol (R50, R52, R53)
All budgets are measured on the published reference machine.
- **Cold builds:** faster than 200k LOC/s, i.e. **≤ 390 ms per 100k LOC** for a debug `bl build`.
- **Warm rebuilds:** **under 50 ms at p95** from save to a *runnable* replacement. The budget covers:
  - reparsing and rechecking;
  - **reverse-edge recomputation of resource summaries** (frame size, stack depth, `may_call_witness`, caps used, instantiation budgets);
  - codegen;
  - **atomic publication** by rename.
  
  If any budget is exceeded, publication fails.
- **Honest token counts.**
  - Counts use a pinned public BPE vocabulary, whose hash is recorded.
  - They are measured on `bl fmt` output, contracts included.
  - They are compared against Go and Rust programs that pass identical tests, and the raw counts are published.

### 8.3 Layout-Descriptor Debug ABI (R48, R49, G1-#7)
- **Debug builds** compile each generic body once and pass it a hidden layout descriptor: size, alignment, offsets, and copy/eq/hash entry points.
- **Generic-sized locals** live in an aligned frame extension computed at function entry. The **whole** extension is capped at 4 KiB (C021).
- **Release builds** monomorphize. Each distinct instantiation key counts against `instantiations_max` (default 4096) and `instantiation_bytes_max` (default 64 MiB).
  - Exceeding either budget is C020, raised before publication.
  - There is no fallback to cloning or to the heap.
- **Debug and default release builds lower the identical checked MIR.** Every trap and contract check is inserted before lowering.

## What crosses a package boundary

One directory is one package; the nodes in the import DAG are packages, and `<pkg>.blmeta` is the package interface summary. An importer needs the exported signatures, layouts, contracts and relevant witness information, not a textual inclusion of dependency source. “Single-pass” describes the forward parse, not a requirement to know an identifier's meaning when its tokens are read. For example, the parser records a bracket suffix once; resolution distinguishes generic instantiation from indexing.

Resource dependencies can change even when an interface does not. Suppose a helper acquires a larger local array without changing its signature. Its caller still type-checks, but the maximum stack required along that call path may have increased. Recompute the affected summaries **from callee to callers**, including witness targets, before publishing the replacement. A signature-cache hit is not a stack-budget check.

## Reading the numbers

The cold design budget is **390 ms per 100,000 LOC**, about **256,410 LOC/s**. The tighter engineering budget for a resident, ordinary body edit is **28 ms p95** with stable ABI and unchanged call edges. The constitutional warm gate remains **under 50 ms p95**. Neither figure is a reported benchmark result. Timing stops at a runnable replacement, not at the last parser token, type-check result or emitted object file.

The generic limits likewise measure different costs. `C021` bounds the aligned extension for one debug invocation, including padding across all its generic-sized locals. `C020` bounds growth across distinct release instantiations, even if each individual frame is small. Neither replaces `T070`, the separate 64 KiB limit on an individual by-value object.
