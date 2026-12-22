if exists('b:did_indent')
  finish
endif
let b:did_indent = 1

setlocal indentexpr=MuruIndent(v:lnum) autoindent
let b:undo_indent = 'setlocal indentexpr< autoindent<'

if exists('*MuruIndent')
  finish
endif

" Lines that open a block are followed by an indented one; others keep their indentation.
function MuruIndent(lnum)
  let previous = prevnonblank(a:lnum - 1)
  if previous == 0
    return 0
  endif
  let text = substitute(getline(previous), '\s*#.*$', '', '')
  let opens = text =~# '\%(=\|=>\|->\|\<then\|\<else\)\s*$' || text =~# '\<match\>[^>]*$'
  return indent(previous) + (opens ? shiftwidth() : 0)
endfunction
