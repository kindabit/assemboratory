/**
 * 根据文件名推断 Monaco 语言 ID。
 *
 * 只返回 Monaco 官方 basic-languages 中存在的 ID；未知扩展名回退到
 * `plaintext`，避免把未注册的 ID 交给 `createModel`。
 */

const EXTENSION_LANGUAGES: Readonly<Record<string, string>> = {
  abap: 'abap',
  bat: 'bat',
  bicep: 'bicep',
  c: 'c',
  cc: 'cpp',
  cfg: 'ini',
  clj: 'clojure',
  cljs: 'clojure',
  cmd: 'bat',
  coffee: 'coffee',
  conf: 'ini',
  cpp: 'cpp',
  cs: 'csharp',
  csh: 'shell',
  csp: 'csp',
  css: 'css',
  cxx: 'cpp',
  dart: 'dart',
  ecl: 'ecl',
  edn: 'clojure',
  elixir: 'elixir',
  env: 'ini',
  ex: 'elixir',
  exs: 'elixir',
  fish: 'shell',
  flow: 'flow9',
  fs: 'fsharp',
  fsi: 'fsharp',
  fsx: 'fsharp',
  go: 'go',
  gql: 'graphql',
  graphql: 'graphql',
  h: 'c',
  hcl: 'hcl',
  hh: 'cpp',
  hpp: 'cpp',
  htm: 'html',
  html: 'html',
  ini: 'ini',
  java: 'java',
  js: 'javascript',
  json: 'json',
  jsonc: 'json',
  jsx: 'javascript',
  jl: 'julia',
  ksh: 'shell',
  kt: 'kotlin',
  kts: 'kotlin',
  less: 'less',
  lua: 'lua',
  m: 'objective-c',
  md: 'markdown',
  mdx: 'markdown',
  mk: 'makefile',
  ml: 'fsharp',
  mm: 'objective-c',
  mts: 'typescript',
  pas: 'pascal',
  php: 'php',
  pl: 'perl',
  plist: 'xml',
  pm: 'perl',
  proto: 'protobuf',
  ps1: 'powershell',
  psm1: 'powershell',
  py: 'python',
  pyi: 'python',
  r: 'r',
  rb: 'ruby',
  rs: 'rust',
  sass: 'scss',
  scala: 'scala',
  scss: 'scss',
  sh: 'shell',
  sol: 'solidity',
  sql: 'sql',
  svg: 'xml',
  swift: 'swift',
  tcl: 'tcl',
  tf: 'hcl',
  tfvars: 'hcl',
  toml: 'ini',
  ts: 'typescript',
  tsx: 'typescript',
  twig: 'twig',
  txt: 'plaintext',
  vb: 'vb',
  vue: 'html',
  wgsl: 'wgsl',
  xml: 'xml',
  xsd: 'xml',
  xsl: 'xml',
  yaml: 'yaml',
  yml: 'yaml',
  zsh: 'shell',
}

const FILE_LANGUAGES: Readonly<Record<string, string>> = {
  '.babelrc': 'json',
  '.editorconfig': 'ini',
  '.env': 'ini',
  '.eslintrc': 'json',
  '.gitignore': 'plaintext',
  '.npmrc': 'ini',
  '.prettierrc': 'json',
  'CMakeLists.txt': 'plaintext',
  Dockerfile: 'dockerfile',
  Gemfile: 'ruby',
  Makefile: 'makefile',
  Procfile: 'plaintext',
  Rakefile: 'ruby',
}

function baseName(path: string): string {
  const normalized = path.replace(/[\\/]+$/, '')
  const separator = Math.max(
    normalized.lastIndexOf('/'),
    normalized.lastIndexOf('\\'),
  )
  return separator >= 0 ? normalized.slice(separator + 1) : normalized
}

/** 根据路径返回 Monaco 注册的语言 ID。 */
export function detectLanguage(path: string): string {
  const name = baseName(path)
  const exact = FILE_LANGUAGES[name]
  if (exact !== undefined) {
    return exact
  }

  if (name.toLowerCase().startsWith('dockerfile')) {
    return 'dockerfile'
  }

  const dot = name.lastIndexOf('.')
  if (dot < 0 || dot === name.length - 1) {
    return 'plaintext'
  }

  return EXTENSION_LANGUAGES[name.slice(dot + 1).toLowerCase()] ?? 'plaintext'
}
