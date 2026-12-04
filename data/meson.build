desktop_file = i18n.merge_file(
        input: 'io.github.riyaniii.Conversations.desktop.in',
       output: 'io.github.riyaniii.Conversations.desktop',
         type: 'desktop',
       po_dir: '../po',
      install: true,
  install_dir: get_option('datadir') / 'applications'
)

desktop_utils = find_program('desktop-file-validate', required: false)
if desktop_utils.found()
  test('Validate desktop file', desktop_utils, args: [desktop_file])
endif

appstream_file = i18n.merge_file(
        input: 'io.github.riyaniii.Conversations.metainfo.xml.in',
       output: 'io.github.riyaniii.Conversations.metainfo.xml',
       po_dir: '../po',
      install: true,
  install_dir: get_option('datadir') / 'metainfo'
)

appstreamcli = find_program('appstreamcli', required: false, disabler: true)
test('Validate appstream file', appstreamcli,
     args: ['validate', '--no-net', '--explain', appstream_file])

install_data('io.github.riyaniii.Conversations.gschema.xml',
  install_dir: get_option('datadir') / 'glib-2.0' / 'schemas'
)

compile_schemas = find_program('glib-compile-schemas', required: false, disabler: true)
test('Validate schema file',
     compile_schemas,
     args: ['--strict', '--dry-run', meson.current_source_dir()])

install_data('io.github.riyaniii.Conversations.search-provider.ini',
  install_dir: get_option('datadir') / 'gnome-shell' / 'search-providers'
)

service_conf = configuration_data()
service_conf.set('bindir', get_option('prefix') / get_option('bindir'))
configure_file(
  input: 'io.github.riyaniii.Conversations.service.in',
  output: 'io.github.riyaniii.Conversations.service',
  configuration: service_conf,
  install_dir: get_option('datadir') / 'dbus-1' / 'services'
)

install_data(
  'sounds/receive.wav',
  'sounds/alert.wav',
  install_dir: get_option('datadir') / meson.project_name() / 'sounds',
)

install_data('sounds/README.md',
  rename: 'PIDGIN-SOUNDS.md',
  install_dir: get_option('datadir') / 'licenses' / 'io.github.riyaniii.Conversations',
)

subdir('icons')
