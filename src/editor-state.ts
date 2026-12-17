import type ace from 'ace-builds'

export interface EditorSnapshot {
  text: string
  selection: ReturnType<ace.Ace.Selection['toJSON']>
  undo: object
  top: number
  left: number
}
