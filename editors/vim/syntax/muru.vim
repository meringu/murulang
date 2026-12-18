if exists('b:current_syntax')
  finish
endif

syntax keyword muruKeyword if then else match
syntax keyword muruOperatorWord and or not
syntax keyword muruBoolean true false
syntax keyword muruType i32 i64 f32 f64 bool
syntax match muruDefinition /^\%(\%(import\|export\|type\)\>\)\@![A-Za-z_]\w*/
syntax match muruDeclaration /^\%(import\|export\|type\)\>/ nextgroup=muruName skipwhite
syntax match muruName /\w\+/ contained nextgroup=muruFrom skipwhite
syntax match muruFrom /\<from\>/ contained
syntax match muruNumber /\<\%(0x[0-9a-fA-F_]\+\|0b[01_]\+\|\d[0-9_]*\%(\.\d[0-9_]*\)\?\%([eE][+-]\?\d\+\)\?\)\>/
syntax match muruBuiltin /\.\@<!\<\%(abs\|min\|max\|sqrt\|floor\|ceil\|trunc\|round\|copysign\|popcount\|leading_zeros\|trailing_zeros\|rotate_left\|rotate_right\|to_bits\|from_bits\)(\@=/
syntax match muruOperator /->\||>\|==\|!=\|<=\|>=\|<<\|>>>\?\|[-+*\/%&|^<>=:]/
syntax region muruString start=/"/ end=/"/ oneline
syntax match muruComment /#.*$/ contains=@Spell

highlight default link muruKeyword Conditional
highlight default link muruOperatorWord Operator
highlight default link muruBoolean Boolean
highlight default link muruType Type
highlight default link muruDefinition Function
highlight default link muruDeclaration Statement
highlight default link muruName Function
highlight default link muruFrom Statement
highlight default link muruNumber Number
highlight default link muruBuiltin Function
highlight default link muruOperator Operator
highlight default link muruString String
highlight default link muruComment Comment

let b:current_syntax = 'muru'
