<script setup>
import { LATEST, LINUX, REPO, VERSION, WEB_APP, WINDOWS, WINDOWS_ZIP } from '../data'
</script>

<template>
  <section id="download" class="wrap py-14 lg:py-20">
    <h2 class="h2">Get ncCreateCAD {{ VERSION }}</h2>
    <div class="mt-8 grid gap-6 md:grid-cols-2">
      <div class="flex min-w-0 flex-col rounded border border-base-300 p-6">
        <h3 class="text-2xl">Windows</h3>
        <p class="mt-2 mb-5 leading-relaxed">Run the installer. It needs no administrator. Windows may warn you about a program it does not know. To run it without installing, get the <a class="link link-secondary" :href="WINDOWS_ZIP">.zip</a>.</p>
        <a :href="WINDOWS" class="btn btn-primary mt-auto self-start">Download the installer</a>
      </div>
      <div class="flex min-w-0 flex-col rounded border border-base-300 p-6">
        <h3 class="text-2xl">Linux</h3>
        <p class="mt-2 leading-relaxed">The script adds it to the applications menu. <code class="whitespace-nowrap">--remove</code> undoes that.</p>
        <pre class="my-4 overflow-x-auto rounded bg-neutral p-3 text-sm text-neutral-content"><code>tar -xzf nccreatecad-linux-x64.tar.gz
./nccreatecad/install.sh</code></pre>
        <a :href="LINUX" class="btn btn-primary mt-auto self-start">Download the .tar.gz</a>
      </div>
    </div>
    <div class="mt-6 flex min-w-0 flex-col gap-3 rounded border border-base-300 p-6 md:flex-row md:items-center">
      <div class="min-w-0">
        <h3 class="text-2xl">In the browser</h3>
        <p class="mt-2 leading-relaxed">Nothing to install: it runs on your computer, in Chrome, Edge, Firefox or Safari, and nothing is uploaded. Save keeps your parts, assemblies and drawings in the browser, and Download a Copy saves them as files. The first start loads about 14 MB. The desktop program is faster and has the AI assistant.</p>
      </div>
      <a :href="WEB_APP" target="_blank" rel="noopener" class="btn btn-outline md:ml-auto self-start md:self-center">Open in the browser</a>
    </div>
    <p class="mt-5">
      Older versions are on the <a class="link link-secondary" :href="LATEST.replace('/latest', '')">releases page</a>. To build it yourself, see the <a class="link link-secondary" :href="`${REPO}#build-from-source`">README</a>.
    </p>
  </section>
</template>
