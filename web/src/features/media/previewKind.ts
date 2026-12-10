export type PreviewKind = 'image' | 'video' | 'audio' | 'embedded' | 'unsupported'

export function previewKind(mime: string): PreviewKind {
  if (mime.startsWith('image/')) return 'image'
  if (mime.startsWith('video/')) return 'video'
  if (mime.startsWith('audio/')) return 'audio'
  if (mime.startsWith('text/') || mime === 'application/pdf') return 'embedded'
  return 'unsupported'
}
