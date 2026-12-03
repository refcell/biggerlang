import{u as s,j as e}from"./index-DDhDjGQY.js";const a={title:"Compiler architecture",description:"The forward frontend, package interfaces, checked MIR, generic ABI, and publication budgets for a runnable debug build."};function r(i){const n={a:"a",code:"code",div:"div",em:"em",h1:"h1",h2:"h2",h3:"h3",header:"header",li:"li",ol:"ol",p:"p",strong:"strong",ul:"ul",...s(),...i.components};return e.jsxs(e.Fragment,{children:[e.jsx(n.header,{children:e.jsxs(n.h1,{id:"compiler-architecture",children:["Compiler architecture",e.jsx(n.a,{"aria-hidden":"true",tabIndex:"-1",href:"#compiler-architecture",children:e.jsx(n.div,{"data-autolink-icon":!0})})]})}),`
`,e.jsx(n.p,{children:"A runnable build must not wait on an SMT solver. The compiler checks types, ownership and resource limits before publication; the verifier consumes obligations separately. A proof can change executable code only in an explicitly certified release build."}),`
`,e.jsxs(n.h2,{id:"8-go-speed-compiler-architecture-layout-descriptor-abi--budgets",children:["§8. Go-Speed Compiler Architecture, Layout-Descriptor ABI & Budgets",e.jsx(n.a,{"aria-hidden":"true",tabIndex:"-1",href:"#8-go-speed-compiler-architecture-layout-descriptor-abi--budgets",children:e.jsx(n.div,{"data-autolink-icon":!0})})]}),`
`,e.jsxs(n.h3,{id:"81-single-pass-forward-frontend-r46-r47",children:["8.1 Single-Pass Forward Frontend (R46, R47)",e.jsx(n.a,{"aria-hidden":"true",tabIndex:"-1",href:"#81-single-pass-forward-frontend-r46-r47",children:e.jsx(n.div,{"data-autolink-icon":!0})})]}),`
`,e.jsxs(n.ul,{children:[`
`,e.jsxs(n.li,{children:[`
`,e.jsx(n.strong,{children:"Pipeline:"}),`
`,e.jsxs(n.ol,{children:[`
`,e.jsx(n.li,{children:"lex;"}),`
`,e.jsx(n.li,{children:"LL(1) parse, with zero backtracking, no symbol lookup, no comptime, and a nesting cap of 128 (P090);"}),`
`,e.jsx(n.li,{children:"resolve;"}),`
`,e.jsx(n.li,{children:"first-order typing, modes and Tier 0;"}),`
`,e.jsx(n.li,{children:"checked MIR;"}),`
`,e.jsx(n.li,{children:"codegen."}),`
`]}),`
`]}),`
`,e.jsxs(n.li,{children:[`
`,e.jsxs(n.strong,{children:["No SMT in ",e.jsx(n.code,{children:"bl check"})," or ",e.jsx(n.code,{children:"bl build"}),"."]}),`
`]}),`
`,e.jsxs(n.li,{children:[e.jsx(n.strong,{children:"Parallelism."})," Packages are processed in parallel in DAG order. Items within a package are processed in parallel once their signatures are known."]}),`
`]}),`
`,e.jsxs(n.h3,{id:"82-latency-budgets--honest-bpe-token-protocol-r50-r52-r53",children:["8.2 Latency Budgets & Honest BPE Token Protocol (R50, R52, R53)",e.jsx(n.a,{"aria-hidden":"true",tabIndex:"-1",href:"#82-latency-budgets--honest-bpe-token-protocol-r50-r52-r53",children:e.jsx(n.div,{"data-autolink-icon":!0})})]}),`
`,e.jsx(n.p,{children:"All budgets are measured on the published reference machine."}),`
`,e.jsxs(n.ul,{children:[`
`,e.jsxs(n.li,{children:[`
`,e.jsxs(n.p,{children:[e.jsx(n.strong,{children:"Cold builds:"})," faster than 200k LOC/s, i.e. ",e.jsx(n.strong,{children:"≤ 390 ms per 100k LOC"})," for a debug ",e.jsx(n.code,{children:"bl build"}),"."]}),`
`]}),`
`,e.jsxs(n.li,{children:[`
`,e.jsxs(n.p,{children:[e.jsx(n.strong,{children:"Warm rebuilds:"})," ",e.jsx(n.strong,{children:"under 50 ms at p95"})," from save to a ",e.jsx(n.em,{children:"runnable"})," replacement. The budget covers:"]}),`
`,e.jsxs(n.ul,{children:[`
`,e.jsx(n.li,{children:"reparsing and rechecking;"}),`
`,e.jsxs(n.li,{children:[e.jsx(n.strong,{children:"reverse-edge recomputation of resource summaries"})," (frame size, stack depth, ",e.jsx(n.code,{children:"may_call_witness"}),", caps used, instantiation budgets);"]}),`
`,e.jsx(n.li,{children:"codegen;"}),`
`,e.jsxs(n.li,{children:[e.jsx(n.strong,{children:"atomic publication"})," by rename."]}),`
`]}),`
`,e.jsx(n.p,{children:"If any budget is exceeded, publication fails."}),`
`]}),`
`,e.jsxs(n.li,{children:[`
`,e.jsx(n.strong,{children:"Honest token counts."}),`
`,e.jsxs(n.ul,{children:[`
`,e.jsx(n.li,{children:"Counts use a pinned public BPE vocabulary, whose hash is recorded."}),`
`,e.jsxs(n.li,{children:["They are measured on ",e.jsx(n.code,{children:"bl fmt"})," output, contracts included."]}),`
`,e.jsx(n.li,{children:"They are compared against Go and Rust programs that pass identical tests, and the raw counts are published."}),`
`]}),`
`]}),`
`]}),`
`,e.jsxs(n.h3,{id:"83-layout-descriptor-debug-abi-r48-r49-g1-7",children:["8.3 Layout-Descriptor Debug ABI (R48, R49, G1-#7)",e.jsx(n.a,{"aria-hidden":"true",tabIndex:"-1",href:"#83-layout-descriptor-debug-abi-r48-r49-g1-7",children:e.jsx(n.div,{"data-autolink-icon":!0})})]}),`
`,e.jsxs(n.ul,{children:[`
`,e.jsxs(n.li,{children:[e.jsx(n.strong,{children:"Debug builds"})," compile each generic body once and pass it a hidden layout descriptor: size, alignment, offsets, and copy/eq/hash entry points."]}),`
`,e.jsxs(n.li,{children:[e.jsx(n.strong,{children:"Generic-sized locals"})," live in an aligned frame extension computed at function entry. The ",e.jsx(n.strong,{children:"whole"})," extension is capped at 4 KiB (C021)."]}),`
`,e.jsxs(n.li,{children:[e.jsx(n.strong,{children:"Release builds"})," monomorphize. Each distinct instantiation key counts against ",e.jsx(n.code,{children:"instantiations_max"})," (default 4096) and ",e.jsx(n.code,{children:"instantiation_bytes_max"})," (default 64 MiB).",`
`,e.jsxs(n.ul,{children:[`
`,e.jsx(n.li,{children:"Exceeding either budget is C020, raised before publication."}),`
`,e.jsx(n.li,{children:"There is no fallback to cloning or to the heap."}),`
`]}),`
`]}),`
`,e.jsxs(n.li,{children:[e.jsx(n.strong,{children:"Debug and default release builds lower the identical checked MIR."})," Every trap and contract check is inserted before lowering."]}),`
`]}),`
`,e.jsxs(n.h2,{id:"what-crosses-a-package-boundary",children:["What crosses a package boundary",e.jsx(n.a,{"aria-hidden":"true",tabIndex:"-1",href:"#what-crosses-a-package-boundary",children:e.jsx(n.div,{"data-autolink-icon":!0})})]}),`
`,e.jsxs(n.p,{children:["One directory is one package; the nodes in the import DAG are packages, and ",e.jsx(n.code,{children:"<pkg>.blmeta"})," is the package interface summary. An importer needs the exported signatures, layouts, contracts and relevant witness information, not a textual inclusion of dependency source. “Single-pass” describes the forward parse, not a requirement to know an identifier's meaning when its tokens are read. For example, the parser records a bracket suffix once; resolution distinguishes generic instantiation from indexing."]}),`
`,e.jsxs(n.p,{children:["Resource dependencies can change even when an interface does not. Suppose a helper acquires a larger local array without changing its signature. Its caller still type-checks, but the maximum stack required along that call path may have increased. Recompute the affected summaries ",e.jsx(n.strong,{children:"from callee to callers"}),", including witness targets, before publishing the replacement. A signature-cache hit is not a stack-budget check."]}),`
`,e.jsxs(n.h2,{id:"reading-the-numbers",children:["Reading the numbers",e.jsx(n.a,{"aria-hidden":"true",tabIndex:"-1",href:"#reading-the-numbers",children:e.jsx(n.div,{"data-autolink-icon":!0})})]}),`
`,e.jsxs(n.p,{children:["The cold design budget is ",e.jsx(n.strong,{children:"390 ms per 100,000 LOC"}),", about ",e.jsx(n.strong,{children:"256,410 LOC/s"}),". The tighter engineering budget for a resident, ordinary body edit is ",e.jsx(n.strong,{children:"28 ms p95"})," with stable ABI and unchanged call edges. The constitutional warm gate remains ",e.jsx(n.strong,{children:"under 50 ms p95"}),". Neither figure is a reported benchmark result. Timing stops at a runnable replacement, not at the last parser token, type-check result or emitted object file."]}),`
`,e.jsxs(n.p,{children:["The generic limits likewise measure different costs. ",e.jsx(n.code,{children:"C021"})," bounds the aligned extension for one debug invocation, including padding across all its generic-sized locals. ",e.jsx(n.code,{children:"C020"})," bounds growth across distinct release instantiations, even if each individual frame is small. Neither replaces ",e.jsx(n.code,{children:"T070"}),", the separate 64 KiB limit on an individual by-value object."]})]})}function d(i={}){const{wrapper:n}={...s(),...i.components};return n?e.jsx(n,{...i,children:e.jsx(r,{...i})}):r(i)}export{d as default,a as frontmatter};
