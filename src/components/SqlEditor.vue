<script setup lang="ts">
import { onBeforeUnmount, onMounted, onUnmounted, ref, watch, watchEffect } from 'vue'
import ace from 'ace-builds'
import 'ace-builds/src-noconflict/mode-mysql'
import 'ace-builds/src-noconflict/theme-tomorrow_night'
import { api, type DatabaseEngine, type ObjectList } from '../api'
import { t } from '../i18n'
import { theme, isLightTheme } from '../settings'
import type { EditorSnapshot } from '../editor-state'
import { quoteIdentifier, statementAt } from '../sql'

const props = defineProps<{ objects?: ObjectList['objects']; state?: EditorSnapshot; editorKey?: number; readOnly?: boolean; engine?: DatabaseEngine }>()
const model = defineModel<string>({ required: true })
const emit = defineEmits<{ run: []; snapshot: [id: number, state: EditorSnapshot]; formatError: [problem: unknown] }>()
const host = ref<HTMLElement>()
let editor: ace.Ace.Editor | undefined
let observer: ResizeObserver | undefined
const columns = new Map<string, Promise<string[]>>()

watch(() => props.objects, () => columns.clear())

const completer: ace.Ace.Completer = {
  triggerCharacters: ['.'],
  getCompletions(_editor, session, position, prefix, callback) {
    const before = session.getLine(position.row).slice(0, position.column - prefix.length)
    const standardQuotes = props.engine === 'postgres' || props.engine === 'sqlite'
    const qualifier = (standardQuotes ? /(?:"((?:""|[^"])+)"|([\w$]+))\.\s*$/ : /(?:`((?:``|[^`])+)`|([\w$]+))\.\s*$/).exec(before)
    const quote = standardQuotes ? '"' : '\u0060'
    const tableName = qualifier?.[1]?.replaceAll(quote + quote, quote) ?? qualifier?.[2]?.toLocaleLowerCase()
    const table = props.objects?.find((object) =>
      props.engine === 'postgres' ? object.name === tableName : object.name.toLocaleLowerCase() === tableName?.toLocaleLowerCase())
    const wanted = prefix.toLocaleLowerCase()
    const choices = (names: string[], kind: 'editorColumn' | 'editorTable') => names
      .filter((name) => name.toLocaleLowerCase().startsWith(wanted))
      .slice(0, 120)
      .map((name) => ({ caption: name, value: quoteIdentifier(name, props.engine), meta: t(kind), score: 1000 }))

    if (!table) {
      callback(null, choices(props.objects?.map((object) => object.name) ?? [], 'editorTable'))
      return
    }

    const key = JSON.stringify([table.schema, table.name])
    let lookup = columns.get(key)
    if (!lookup) {
      if (columns.size === 32) columns.delete(columns.keys().next().value!)
      lookup = api.columns(table.schema, table.name)
      columns.set(key, lookup)
    }
    void lookup.then(
      (names) => callback(null, choices(names, 'editorColumn')),
      () => {
        if (columns.get(key) === lookup) columns.delete(key)
        callback(null, [])
      },
    )
  },
}

onMounted(() => {
  if (!host.value) return
  editor = ace.edit(host.value, {
    mode: 'ace/mode/mysql',
    theme: 'ace/theme/tomorrow_night',
    fontSize: 13,
    fontFamily: 'ui-monospace, SFMono-Regular, Menlo, Consolas, monospace',
    showPrintMargin: false,
    scrollPastEnd: 0.2,
    tabSize: 2,
    useSoftTabs: true,
    useWorker: false,
    highlightActiveLine: true,
    readOnly: props.readOnly ?? false,
  })
  editor.setValue(model.value, -1)
  watchEffect(() => {
    const target = editor
    if (!target) return
    const engine = props.engine
    if (engine === 'postgres' || engine === 'sqlite') {
      const mode = engine === 'postgres'
        ? import('ace-builds/src-noconflict/mode-pgsql')
        : import('ace-builds/src-noconflict/mode-sql')
      void mode.then(() => {
        if (editor === target && props.engine === engine) target.session.setMode(engine === 'postgres' ? 'ace/mode/pgsql' : 'ace/mode/sql')
      })
    } else target.session.setMode('ace/mode/mysql')
  })
  if (props.state?.text === model.value) {
    editor.session.getUndoManager().fromJSON(props.state.undo)
    editor.selection.fromJSON(props.state.selection)
    editor.session.setScrollTop(props.state.top)
    editor.session.setScrollLeft(props.state.left)
  }
  watchEffect(() => {
    const target = editor
    if (!target) return
    if (isLightTheme(theme.value)) {
      void import('../ace-light').then(() => {
        if (editor === target && isLightTheme(theme.value)) target.setTheme('ace/theme/textmate')
      })
    } else {
      target.setTheme('ace/theme/tomorrow_night')
    }
  })
  editor.renderer.setPadding(14)
  editor.renderer.setScrollMargin(14, 14, 0, 0)
  watchEffect(() => editor?.textInput.getElement().setAttribute('aria-label', t('sqlEditor')))
  editor.on('change', () => {
    if (editor) model.value = editor.getValue()
  })
  editor.commands.addCommand({
    name: 'TableBeeRun',
    bindKey: { win: 'Ctrl-Enter', mac: 'Command-Enter' },
    exec: () => emit('run'),
  })
  editor.commands.addCommand({
    name: 'TableBeeFormat',
    bindKey: { win: 'Ctrl-Alt-F', mac: 'Command-Shift-F' },
    exec: () => { void formatCurrent() },
  })
  watchEffect(() => {
    const target = editor
    if (!target || !props.objects?.length) return
    void import('../ace-completion').then(() => {
      if (editor === target) {
        target.setOptions({ enableBasicAutocompletion: [completer], enableLiveAutocompletion: [completer] })
      }
    })
  })
  observer = new ResizeObserver(() => editor?.resize())
  observer.observe(host.value)
})

watch(model, (text) => {
  if (editor && editor.getValue() !== text) editor.setValue(text, -1)
})

onBeforeUnmount(() => {
  if (editor && props.editorKey !== undefined) {
    emit('snapshot', props.editorKey, {
      text: editor.getValue(),
      selection: editor.selection.toJSON(),
      undo: editor.session.getUndoManager().toJSON(),
      top: editor.session.getScrollTop(),
      left: editor.session.getScrollLeft(),
    })
  }
})

onUnmounted(() => {
  observer?.disconnect()
  editor?.destroy()
  editor = undefined
})

function currentRange() {
  if (!editor) return
  if (!editor.selection.isEmpty()) return editor.getSelectionRange()
  const document = editor.session.getDocument()
  const offset = document.positionToIndex(editor.getCursorPosition())
  const range = statementAt(editor.getValue(), offset, props.engine)
  if (!range) return
  const start = document.indexToPosition(range.start)
  const end = document.indexToPosition(range.end)
  return new ace.Range(start.row, start.column, end.row, end.column)
}

function selectedSql() {
  const range = currentRange()
  return editor && range ? editor.session.getTextRange(range).trim() : ''
}

async function formatCurrent(whole = false) {
  const target = editor
  if (!target) return
  const last = target.session.getLength() - 1
  const range = whole ? new ace.Range(0, 0, last, target.session.getLine(last).length) : currentRange()
  if (!range) return
  const sql = target.session.getTextRange(range)
  const before = target.getValue()
  try {
    const { formatDialect, mysql, postgresql, sqlite } = await import('sql-formatter')
    if (editor === target && target.getValue() === before) {
      target.session.replace(range, formatDialect(sql, { dialect: props.engine === 'postgres' ? postgresql : props.engine === 'sqlite' ? sqlite : mysql }))
    }
  } catch (problem) {
    if (editor === target) emit('formatError', problem)
  }
}

defineExpose({ selectedSql, formatCurrent })
</script>

<template>
  <div ref="host" class="sql-editor"></div>
</template>
