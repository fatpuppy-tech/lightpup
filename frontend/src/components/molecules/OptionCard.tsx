type OptionCardProps = {
  title: string
  description?: string
  selected: boolean
  onSelect: () => void
}

/** One choice out of a few, shown as a card. */
export function OptionCard({ title, description, selected, onSelect }: OptionCardProps) {
  return (
    <button
      type="button"
      aria-pressed={selected}
      onClick={onSelect}
      className={`cursor-pointer rounded-lg border p-4 text-left transition-colors ${
        selected
          ? 'border-emerald-500 bg-emerald-500/10'
          : 'border-zinc-700 bg-zinc-900 hover:border-zinc-600'
      }`}
    >
      <div className="font-medium text-zinc-100">{title}</div>
      {description && <div className="mt-0.5 text-xs text-zinc-500">{description}</div>}
    </button>
  )
}
