import volumeTable from './volumes.json'
import blank from './plate.cadio?raw'
import rust from './plate-224.rs?raw'

export const volumes: Record<number, number> = volumeTable
const format = new Intl.NumberFormat('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 })

// The slider uses tenths of a millimetre so the key is also the render and sample ID.
export const diameter = (key: number) => (key / 10).toFixed(1)
export const volume = (key: number) => format.format(volumes[key]) + ' mm³'
export const gap = (key: number) => (key > 220 ? '+' : '') + ((key - 220) / 20).toFixed(2) + ' mm'
export const source = (key: number) => rust.replace('= 22.4;', '= ' + diameter(key) + ';')
export const parameter = (key: number) => 'doc.set_parameter\n' + JSON.stringify({ name: 'bore', expr: diameter(key) }, null, 2)

export function downloadPlate(key: number) {
  const documentText = blank.replace('! param bore = 21', '! param bore = ' + diameter(key))
    .replace('"radius":10.5', '"radius":' + key / 20)
  const link = document.createElement('a')
  link.download = 'plate-' + diameter(key) + '.cadio'
  link.href = URL.createObjectURL(new Blob([documentText], { type: 'text/plain' }))
  link.click()
  setTimeout(() => URL.revokeObjectURL(link.href), 1000)
}
