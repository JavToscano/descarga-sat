import { mount } from 'svelte'
import './app.css'
import App from './App.svelte'

import { api } from '$lib/api'

// Todo error de la interfaz queda en el archivo de registro (carpeta de logs de la app).
window.addEventListener('error', (e) => { api.logFrontend('error', `${e.message} (${e.filename}:${e.lineno})`) })
window.addEventListener('unhandledrejection', (e) => { api.logFrontend('error', `promesa rechazada: ${e.reason instanceof Error ? e.reason.stack ?? e.reason.message : String(e.reason)}`) })

export default mount(App, { target: document.getElementById('app')! })
