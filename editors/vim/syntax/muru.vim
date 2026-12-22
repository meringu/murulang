if exists('b:current_syntax')
  finish
endif

syntax keyword muruKeyword if then else match
syntax keyword muruOperatorWord and or not
syntax keyword muruBoolean true false
syntax match muruDefinition /^\%(\%(import\|export\|type\|host\)\>\)\@![a-z_]\w*!\?/
syntax match muruDeclaration /^\%(export\|type\|host\)\>/ nextgroup=muruName skipwhite
syntax match muruName /\w\+!\?/ contained
syntax match muruImport /^import\>.*$/ contains=muruImportWord,muruString,muruComment
syntax match muruImportWord /^import\>\|\<as\>/ contained
syntax match muruFrom /\<from\>\ze\s*"/
syntax match muruNumber /\<\%(0x[0-9a-fA-F_]\+\|0b[01_]\+\|\d[0-9_]*\%(\.\d[0-9_]*\)\?\%([eE][+-]\?\d\+\)\?\)\>/
syntax match muruType /\<\%(i32\|i64\|f32\|f64\|bool\|bytes\|[A-Z]\w*\)\>\.\@!/
syntax match muruBuiltin /\.\@<!\<\%(abs\|min\|max\|sqrt\|floor\|ceil\|trunc\|round\|copysign\|popcount\|leading_zeros\|trailing_zeros\|rotate_left\|rotate_right\|to_bits\|from_bits\|len\|slice\|byte\)(\@=/
syntax match muruOperator /->!\?\|=>\|++\|\.\.\||>\|==\|!=\|<=\|>=\|<<\|>>>\?\|[-+*\/%&|^<>=:]/
syntax match muruEscape /\\\%(x\x\x\|.\)/ contained
syntax region muruString start=/"/ skip=/\\./ end=/"/ oneline contains=muruEscape
syntax match muruCharacter /'\%(\\x\x\x\|\\.\|[^\\']\)'/ contains=muruEscape
syntax match muruComment /#.*$/ contains=@Spell

highlight default link muruKeyword Conditional
highlight default link muruOperatorWord Operator
highlight default link muruBoolean Boolean
highlight default link muruType Type
highlight default link muruDefinition Function
highlight default link muruDeclaration Statement
highlight default link muruName Function
highlight default link muruFrom Statement
highlight default link muruImportWord Include
highlight default link muruEscape SpecialChar
highlight default link muruCharacter Character
highlight default link muruNumber Number
highlight default link muruBuiltin Function
highlight default link muruOperator Operator
highlight default link muruString String
highlight default link muruComment Comment

let b:current_syntax = 'muru'
