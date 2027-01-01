//! The components `sharp ui add` writes, each as shadcn's registry names it, with its files and their text.

/// A component: its name in shadcn's registry, and its files, each with its text.
pub type Component = (&'static str, &'static [(&'static str, &'static str)]);

/// The stylesheet a project without one gets: Tailwind and the colors the components name.
pub const STYLES: &str = include_str!("../../../templates/ui/Web.css");

pub const COMPONENTS: &[Component] = &[
    (
        "accordion",
        &[
            ("Accordion.sharphtml", include_str!("../../../templates/ui/accordion/Accordion.sharphtml")),
            ("AccordionContent.sharphtml", include_str!("../../../templates/ui/accordion/AccordionContent.sharphtml")),
            ("AccordionItem.sharphtml", include_str!("../../../templates/ui/accordion/AccordionItem.sharphtml")),
            ("AccordionTrigger.sharphtml", include_str!("../../../templates/ui/accordion/AccordionTrigger.sharphtml")),
        ],
    ),
    (
        "alert",
        &[
            ("Alert.sharphtml", include_str!("../../../templates/ui/alert/Alert.sharphtml")),
            ("AlertDescription.sharphtml", include_str!("../../../templates/ui/alert/AlertDescription.sharphtml")),
            ("AlertTitle.sharphtml", include_str!("../../../templates/ui/alert/AlertTitle.sharphtml")),
            ("AlertVariant.sharp", include_str!("../../../templates/ui/alert/AlertVariant.sharp")),
        ],
    ),
    (
        "alert-dialog",
        &[
            (
                "AlertDialogAction.sharphtml",
                include_str!("../../../templates/ui/alert-dialog/AlertDialogAction.sharphtml"),
            ),
            (
                "AlertDialogCancel.sharphtml",
                include_str!("../../../templates/ui/alert-dialog/AlertDialogCancel.sharphtml"),
            ),
            (
                "AlertDialogContent.sharphtml",
                include_str!("../../../templates/ui/alert-dialog/AlertDialogContent.sharphtml"),
            ),
            (
                "AlertDialogDescription.sharphtml",
                include_str!("../../../templates/ui/alert-dialog/AlertDialogDescription.sharphtml"),
            ),
            (
                "AlertDialogFooter.sharphtml",
                include_str!("../../../templates/ui/alert-dialog/AlertDialogFooter.sharphtml"),
            ),
            (
                "AlertDialogHeader.sharphtml",
                include_str!("../../../templates/ui/alert-dialog/AlertDialogHeader.sharphtml"),
            ),
            (
                "AlertDialogTitle.sharphtml",
                include_str!("../../../templates/ui/alert-dialog/AlertDialogTitle.sharphtml"),
            ),
            (
                "AlertDialogTrigger.sharphtml",
                include_str!("../../../templates/ui/alert-dialog/AlertDialogTrigger.sharphtml"),
            ),
        ],
    ),
    (
        "aspect-ratio",
        &[("AspectRatio.sharphtml", include_str!("../../../templates/ui/aspect-ratio/AspectRatio.sharphtml"))],
    ),
    (
        "avatar",
        &[
            ("Avatar.sharphtml", include_str!("../../../templates/ui/avatar/Avatar.sharphtml")),
            ("AvatarFallback.sharphtml", include_str!("../../../templates/ui/avatar/AvatarFallback.sharphtml")),
            ("AvatarImage.sharphtml", include_str!("../../../templates/ui/avatar/AvatarImage.sharphtml")),
        ],
    ),
    (
        "badge",
        &[
            ("Badge.sharphtml", include_str!("../../../templates/ui/badge/Badge.sharphtml")),
            ("BadgeVariant.sharp", include_str!("../../../templates/ui/badge/BadgeVariant.sharp")),
        ],
    ),
    (
        "breadcrumb",
        &[
            ("Breadcrumb.sharphtml", include_str!("../../../templates/ui/breadcrumb/Breadcrumb.sharphtml")),
            ("BreadcrumbItem.sharphtml", include_str!("../../../templates/ui/breadcrumb/BreadcrumbItem.sharphtml")),
            ("BreadcrumbLink.sharphtml", include_str!("../../../templates/ui/breadcrumb/BreadcrumbLink.sharphtml")),
            ("BreadcrumbList.sharphtml", include_str!("../../../templates/ui/breadcrumb/BreadcrumbList.sharphtml")),
            ("BreadcrumbPage.sharphtml", include_str!("../../../templates/ui/breadcrumb/BreadcrumbPage.sharphtml")),
            (
                "BreadcrumbSeparator.sharphtml",
                include_str!("../../../templates/ui/breadcrumb/BreadcrumbSeparator.sharphtml"),
            ),
        ],
    ),
    (
        "button",
        &[
            ("Button.sharphtml", include_str!("../../../templates/ui/button/Button.sharphtml")),
            ("ButtonSize.sharp", include_str!("../../../templates/ui/button/ButtonSize.sharp")),
            ("ButtonVariant.sharp", include_str!("../../../templates/ui/button/ButtonVariant.sharp")),
        ],
    ),
    (
        "button-group",
        &[("ButtonGroup.sharphtml", include_str!("../../../templates/ui/button-group/ButtonGroup.sharphtml"))],
    ),
    (
        "card",
        &[
            ("Card.sharphtml", include_str!("../../../templates/ui/card/Card.sharphtml")),
            ("CardAction.sharphtml", include_str!("../../../templates/ui/card/CardAction.sharphtml")),
            ("CardContent.sharphtml", include_str!("../../../templates/ui/card/CardContent.sharphtml")),
            ("CardDescription.sharphtml", include_str!("../../../templates/ui/card/CardDescription.sharphtml")),
            ("CardFooter.sharphtml", include_str!("../../../templates/ui/card/CardFooter.sharphtml")),
            ("CardHeader.sharphtml", include_str!("../../../templates/ui/card/CardHeader.sharphtml")),
            ("CardTitle.sharphtml", include_str!("../../../templates/ui/card/CardTitle.sharphtml")),
        ],
    ),
    ("checkbox", &[("Checkbox.sharphtml", include_str!("../../../templates/ui/checkbox/Checkbox.sharphtml"))]),
    (
        "collapsible",
        &[
            ("Collapsible.sharphtml", include_str!("../../../templates/ui/collapsible/Collapsible.sharphtml")),
            (
                "CollapsibleContent.sharphtml",
                include_str!("../../../templates/ui/collapsible/CollapsibleContent.sharphtml"),
            ),
            (
                "CollapsibleTrigger.sharphtml",
                include_str!("../../../templates/ui/collapsible/CollapsibleTrigger.sharphtml"),
            ),
        ],
    ),
    ("combobox", &[("Combobox.sharphtml", include_str!("../../../templates/ui/combobox/Combobox.sharphtml"))]),
    ("command", &[("Command.sharphtml", include_str!("../../../templates/ui/command/Command.sharphtml"))]),
    ("data-table", &[("DataTable.sharphtml", include_str!("../../../templates/ui/data-table/DataTable.sharphtml"))]),
    (
        "date-picker",
        &[("DatePicker.sharphtml", include_str!("../../../templates/ui/date-picker/DatePicker.sharphtml"))],
    ),
    (
        "dialog",
        &[
            ("DialogClose.sharphtml", include_str!("../../../templates/ui/dialog/DialogClose.sharphtml")),
            ("DialogContent.sharphtml", include_str!("../../../templates/ui/dialog/DialogContent.sharphtml")),
            ("DialogDescription.sharphtml", include_str!("../../../templates/ui/dialog/DialogDescription.sharphtml")),
            ("DialogFooter.sharphtml", include_str!("../../../templates/ui/dialog/DialogFooter.sharphtml")),
            ("DialogHeader.sharphtml", include_str!("../../../templates/ui/dialog/DialogHeader.sharphtml")),
            ("DialogTitle.sharphtml", include_str!("../../../templates/ui/dialog/DialogTitle.sharphtml")),
            ("DialogTrigger.sharphtml", include_str!("../../../templates/ui/dialog/DialogTrigger.sharphtml")),
        ],
    ),
    (
        "drawer",
        &[
            ("DrawerClose.sharphtml", include_str!("../../../templates/ui/drawer/DrawerClose.sharphtml")),
            ("DrawerContent.sharphtml", include_str!("../../../templates/ui/drawer/DrawerContent.sharphtml")),
            ("DrawerDescription.sharphtml", include_str!("../../../templates/ui/drawer/DrawerDescription.sharphtml")),
            ("DrawerFooter.sharphtml", include_str!("../../../templates/ui/drawer/DrawerFooter.sharphtml")),
            ("DrawerHeader.sharphtml", include_str!("../../../templates/ui/drawer/DrawerHeader.sharphtml")),
            ("DrawerTitle.sharphtml", include_str!("../../../templates/ui/drawer/DrawerTitle.sharphtml")),
            ("DrawerTrigger.sharphtml", include_str!("../../../templates/ui/drawer/DrawerTrigger.sharphtml")),
        ],
    ),
    (
        "dropdown-menu",
        &[
            (
                "DropdownMenuContent.sharphtml",
                include_str!("../../../templates/ui/dropdown-menu/DropdownMenuContent.sharphtml"),
            ),
            (
                "DropdownMenuGroup.sharphtml",
                include_str!("../../../templates/ui/dropdown-menu/DropdownMenuGroup.sharphtml"),
            ),
            (
                "DropdownMenuItem.sharphtml",
                include_str!("../../../templates/ui/dropdown-menu/DropdownMenuItem.sharphtml"),
            ),
            (
                "DropdownMenuLabel.sharphtml",
                include_str!("../../../templates/ui/dropdown-menu/DropdownMenuLabel.sharphtml"),
            ),
            (
                "DropdownMenuSeparator.sharphtml",
                include_str!("../../../templates/ui/dropdown-menu/DropdownMenuSeparator.sharphtml"),
            ),
            (
                "DropdownMenuShortcut.sharphtml",
                include_str!("../../../templates/ui/dropdown-menu/DropdownMenuShortcut.sharphtml"),
            ),
            (
                "DropdownMenuTrigger.sharphtml",
                include_str!("../../../templates/ui/dropdown-menu/DropdownMenuTrigger.sharphtml"),
            ),
        ],
    ),
    (
        "empty",
        &[
            ("Empty.sharphtml", include_str!("../../../templates/ui/empty/Empty.sharphtml")),
            ("EmptyContent.sharphtml", include_str!("../../../templates/ui/empty/EmptyContent.sharphtml")),
            ("EmptyDescription.sharphtml", include_str!("../../../templates/ui/empty/EmptyDescription.sharphtml")),
            ("EmptyHeader.sharphtml", include_str!("../../../templates/ui/empty/EmptyHeader.sharphtml")),
            ("EmptyTitle.sharphtml", include_str!("../../../templates/ui/empty/EmptyTitle.sharphtml")),
        ],
    ),
    (
        "field",
        &[
            ("Field.sharphtml", include_str!("../../../templates/ui/field/Field.sharphtml")),
            ("FieldDescription.sharphtml", include_str!("../../../templates/ui/field/FieldDescription.sharphtml")),
            ("FieldError.sharphtml", include_str!("../../../templates/ui/field/FieldError.sharphtml")),
            ("FieldGroup.sharphtml", include_str!("../../../templates/ui/field/FieldGroup.sharphtml")),
            ("FieldLabel.sharphtml", include_str!("../../../templates/ui/field/FieldLabel.sharphtml")),
            ("FieldLegend.sharphtml", include_str!("../../../templates/ui/field/FieldLegend.sharphtml")),
            ("FieldSet.sharphtml", include_str!("../../../templates/ui/field/FieldSet.sharphtml")),
        ],
    ),
    (
        "hover-card",
        &[
            ("HoverCard.sharphtml", include_str!("../../../templates/ui/hover-card/HoverCard.sharphtml")),
            ("HoverCardContent.sharphtml", include_str!("../../../templates/ui/hover-card/HoverCardContent.sharphtml")),
            ("HoverCardTrigger.sharphtml", include_str!("../../../templates/ui/hover-card/HoverCardTrigger.sharphtml")),
        ],
    ),
    ("input", &[("Input.sharphtml", include_str!("../../../templates/ui/input/Input.sharphtml"))]),
    (
        "input-group",
        &[
            ("InputGroup.sharphtml", include_str!("../../../templates/ui/input-group/InputGroup.sharphtml")),
            ("InputGroupAddon.sharphtml", include_str!("../../../templates/ui/input-group/InputGroupAddon.sharphtml")),
            ("InputGroupInput.sharphtml", include_str!("../../../templates/ui/input-group/InputGroupInput.sharphtml")),
        ],
    ),
    (
        "item",
        &[
            ("Item.sharphtml", include_str!("../../../templates/ui/item/Item.sharphtml")),
            ("ItemActions.sharphtml", include_str!("../../../templates/ui/item/ItemActions.sharphtml")),
            ("ItemContent.sharphtml", include_str!("../../../templates/ui/item/ItemContent.sharphtml")),
            ("ItemDescription.sharphtml", include_str!("../../../templates/ui/item/ItemDescription.sharphtml")),
            ("ItemGroup.sharphtml", include_str!("../../../templates/ui/item/ItemGroup.sharphtml")),
            ("ItemMedia.sharphtml", include_str!("../../../templates/ui/item/ItemMedia.sharphtml")),
            ("ItemTitle.sharphtml", include_str!("../../../templates/ui/item/ItemTitle.sharphtml")),
        ],
    ),
    (
        "kbd",
        &[
            ("Kbd.sharphtml", include_str!("../../../templates/ui/kbd/Kbd.sharphtml")),
            ("KbdGroup.sharphtml", include_str!("../../../templates/ui/kbd/KbdGroup.sharphtml")),
        ],
    ),
    ("label", &[("Label.sharphtml", include_str!("../../../templates/ui/label/Label.sharphtml"))]),
    (
        "native-select",
        &[
            ("NativeSelect.sharphtml", include_str!("../../../templates/ui/native-select/NativeSelect.sharphtml")),
            (
                "NativeSelectOptGroup.sharphtml",
                include_str!("../../../templates/ui/native-select/NativeSelectOptGroup.sharphtml"),
            ),
            (
                "NativeSelectOption.sharphtml",
                include_str!("../../../templates/ui/native-select/NativeSelectOption.sharphtml"),
            ),
        ],
    ),
    (
        "pagination",
        &[
            ("Pagination.sharphtml", include_str!("../../../templates/ui/pagination/Pagination.sharphtml")),
            (
                "PaginationContent.sharphtml",
                include_str!("../../../templates/ui/pagination/PaginationContent.sharphtml"),
            ),
            ("PaginationItem.sharphtml", include_str!("../../../templates/ui/pagination/PaginationItem.sharphtml")),
            ("PaginationLink.sharphtml", include_str!("../../../templates/ui/pagination/PaginationLink.sharphtml")),
        ],
    ),
    (
        "popover",
        &[
            ("PopoverContent.sharphtml", include_str!("../../../templates/ui/popover/PopoverContent.sharphtml")),
            ("PopoverTrigger.sharphtml", include_str!("../../../templates/ui/popover/PopoverTrigger.sharphtml")),
        ],
    ),
    ("progress", &[("Progress.sharphtml", include_str!("../../../templates/ui/progress/Progress.sharphtml"))]),
    (
        "radio-group",
        &[
            ("RadioGroup.sharphtml", include_str!("../../../templates/ui/radio-group/RadioGroup.sharphtml")),
            ("RadioGroupItem.sharphtml", include_str!("../../../templates/ui/radio-group/RadioGroupItem.sharphtml")),
        ],
    ),
    (
        "scroll-area",
        &[("ScrollArea.sharphtml", include_str!("../../../templates/ui/scroll-area/ScrollArea.sharphtml"))],
    ),
    ("select", &[("Select.sharphtml", include_str!("../../../templates/ui/select/Select.sharphtml"))]),
    (
        "separator",
        &[
            ("Separator.sharphtml", include_str!("../../../templates/ui/separator/Separator.sharphtml")),
            ("SeparatorOrientation.sharp", include_str!("../../../templates/ui/separator/SeparatorOrientation.sharp")),
        ],
    ),
    (
        "sheet",
        &[
            ("SheetClose.sharphtml", include_str!("../../../templates/ui/sheet/SheetClose.sharphtml")),
            ("SheetContent.sharphtml", include_str!("../../../templates/ui/sheet/SheetContent.sharphtml")),
            ("SheetDescription.sharphtml", include_str!("../../../templates/ui/sheet/SheetDescription.sharphtml")),
            ("SheetFooter.sharphtml", include_str!("../../../templates/ui/sheet/SheetFooter.sharphtml")),
            ("SheetHeader.sharphtml", include_str!("../../../templates/ui/sheet/SheetHeader.sharphtml")),
            ("SheetSide.sharp", include_str!("../../../templates/ui/sheet/SheetSide.sharp")),
            ("SheetTitle.sharphtml", include_str!("../../../templates/ui/sheet/SheetTitle.sharphtml")),
            ("SheetTrigger.sharphtml", include_str!("../../../templates/ui/sheet/SheetTrigger.sharphtml")),
        ],
    ),
    ("skeleton", &[("Skeleton.sharphtml", include_str!("../../../templates/ui/skeleton/Skeleton.sharphtml"))]),
    ("slider", &[("Slider.sharphtml", include_str!("../../../templates/ui/slider/Slider.sharphtml"))]),
    ("sonner", &[("Toaster.sharphtml", include_str!("../../../templates/ui/sonner/Toaster.sharphtml"))]),
    ("spinner", &[("Spinner.sharphtml", include_str!("../../../templates/ui/spinner/Spinner.sharphtml"))]),
    ("switch", &[("Switch.sharphtml", include_str!("../../../templates/ui/switch/Switch.sharphtml"))]),
    (
        "table",
        &[
            ("Table.sharphtml", include_str!("../../../templates/ui/table/Table.sharphtml")),
            ("TableBody.sharphtml", include_str!("../../../templates/ui/table/TableBody.sharphtml")),
            ("TableCaption.sharphtml", include_str!("../../../templates/ui/table/TableCaption.sharphtml")),
            ("TableCell.sharphtml", include_str!("../../../templates/ui/table/TableCell.sharphtml")),
            ("TableFooter.sharphtml", include_str!("../../../templates/ui/table/TableFooter.sharphtml")),
            ("TableHead.sharphtml", include_str!("../../../templates/ui/table/TableHead.sharphtml")),
            ("TableHeader.sharphtml", include_str!("../../../templates/ui/table/TableHeader.sharphtml")),
            ("TableRow.sharphtml", include_str!("../../../templates/ui/table/TableRow.sharphtml")),
        ],
    ),
    ("tabs", &[("Tabs.sharphtml", include_str!("../../../templates/ui/tabs/Tabs.sharphtml"))]),
    ("textarea", &[("Textarea.sharphtml", include_str!("../../../templates/ui/textarea/Textarea.sharphtml"))]),
    ("toggle", &[("Toggle.sharphtml", include_str!("../../../templates/ui/toggle/Toggle.sharphtml"))]),
    (
        "tooltip",
        &[
            ("Tooltip.sharphtml", include_str!("../../../templates/ui/tooltip/Tooltip.sharphtml")),
            ("TooltipContent.sharphtml", include_str!("../../../templates/ui/tooltip/TooltipContent.sharphtml")),
            ("TooltipTrigger.sharphtml", include_str!("../../../templates/ui/tooltip/TooltipTrigger.sharphtml")),
        ],
    ),
];
