import '@fontsource-variable/vazirmatn'
import './app.css'
import { mount } from 'svelte'
import App from './App.svelte'
import { start } from './lib/store.svelte'

mount(App, { target: document.getElementById('app')! })
start()

// The engine going away is shown by the 'reconnecting' bar; each unanswered call need not report it again.
addEventListener('unhandledrejection', (e) => e.reason?.message === 'offline' && e.preventDefault())
